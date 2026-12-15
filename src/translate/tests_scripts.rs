//! What real scripts on this computer use, run as pwsh runs them (2026-12-11: every `.ps1` on Erik's computer was run
//! with pwsh and with proxsh, side by side where nothing they did could change anything, and each difference found
//! is a test here). Each script's expected output is what `pwsh -NoProfile -NonInteractive -File` printed for it.

use super::tests::{ran_as_pwsh, ran_ps1, refused, t};
use crate::testing::{shell_in, temp_dir};

/// What isn't translated stops a script only where it's reached, as a command pwsh can't find does: a function never
/// called and a branch never taken run as the rest does. `proxsh translate`, and a program asking whether to run a
/// block with PowerShell itself, still name it.
#[test]
fn what_isnt_translated_stops_a_script_only_when_it_is_reached() {
    let script = "function Unused { $PSCmdlet.ShouldProcess('x') }\n'before'\nif ($false) { $ExecutionContext.Host }\n'after'\n$ExecutionContext.Host\n'never'";
    let (out, err) = ran_ps1(script);
    assert_eq!(out, "before\nafter\n");
    assert!(err.contains("proxsh can't run this: $ExecutionContext isn't translated") && err.contains("line 5"), "{err}");
    assert_eq!(refused(script), "line 1: $PSCmdlet isn't translated; line 1: the .ShouldProcess() method isn't translated; line 3: $ExecutionContext isn't translated; line 5: $ExecutionContext isn't translated");
    // (An elseif's condition is reached only when the conditions before it are false)
    let (out, err) = ran_ps1("if ($true) {\n  'in'\n} elseif ($ExecutionContext) { }\nif ($false) { } elseif ($ExecutionContext) { }\n'never'");
    assert_eq!(out, "in\n");
    assert!(err.contains("proxsh can't run this: $ExecutionContext isn't translated") && err.contains("line 4"), "{err}");
}

#[test]
fn a_param_block_can_open_on_the_next_line() {
    ran_as_pwsh("param\n(\n    $Name = 'x'\n)\n\"hi $Name\"", "hi x\n");
    assert_eq!(t("Param\n(\n  $A\n)\n$A"), "params(a)\n$a\n");
}

/// A mandatory parameter given nothing stops the script before it starts, naming each one missing, as pwsh does when
/// it can't ask for them (-NonInteractive, or no terminal to ask at).
#[test]
fn mandatory_parameters_given_nothing_stop_it() {
    let (out, err) = ran_ps1("param([Parameter(Mandatory)][string]$A, [Parameter(Mandatory=$true)]$B, $C)\n'ran'");
    assert_eq!(out, "");
    assert!(err.contains("Cannot process command because of one or more missing mandatory parameters: A B."), "{err}");
    let (out, err) = ran_ps1("function F { param([Parameter(Mandatory)]$X, [Parameter(Mandatory = $false)]$Y) \"x=$X\" }\nF -X 1\nF 2\nF\n'never'");
    assert_eq!(out, "x=1\nx=2\n");
    assert!(err.contains("missing mandatory parameters: X."), "{err}");
    // (One bound from the pipeline is given its value as each item comes)
    ran_as_pwsh("function P { param([Parameter(Mandatory, ValueFromPipeline)]$V) process { \"v=$V\" } }\n1, 2 | P", "v=1\nv=2\n");
}

#[test]
fn values_as_real_scripts_use_them() {
    ran_as_pwsh(
        concat!(
            "\"[{0}]\" -f $null\n\"{0:N0}\" -f $null\n\"{0}-{1}\" -f $null, 2\n",
            "$j = '{\"Rust\":{\"code\":10,\"reports\":[1,2]}}' | ConvertFrom-Json\n",
            "$j.psobject.Properties | ForEach-Object { \"$($_.Name): $($_.Value.code) $($_.Value.reports.Count)\" }\n",
            "$h = [ordered]@{ b = 1; a = 2 }\n([PSCustomObject]$h).PSObject.Properties.Name -join ','\n",
            "$port = 1; \"port $port? and ${port}?\"; $b? = 2; ${b?}\n",
            "'x' -is [System.Management.Automation.ErrorRecord]",
        ),
        "[]\n\n-2\nRust: 10 2\nb,a\nport  and 1?\n2\nFalse\n",
    );
}

/// A function's arguments no parameter takes go to its $args as their text, `-name:` and its value when written so.
#[test]
fn arguments_no_parameter_takes_go_to_args() {
    ran_as_pwsh(
        "function f { $args.Count; $args | ForEach-Object { \"[$_]\" } }\nf -m:2 -c Release x\nfunction g([string]$Name) { \"n=$Name\"; $args | ForEach-Object { \"[$_]\" } }\ng -Name a -z 3",
        "5\n[-m:]\n[2]\n[-c]\n[Release]\n[x]\nn=a\n[-z]\n[3]\n",
    );
}

/// Out-String gives the values as they're shown, each line ending with a line end: objects as their tables.
#[test]
fn out_string_gives_values_as_they_are_shown() {
    ran_as_pwsh(
        "$a = \"x\" | Out-String\n\"[$a]\"\n$b = 1, 2 | Out-String\n\"[$b]\"\n$c = @() | Out-String\n\"[$c]\"\n$d = [PSCustomObject]@{ A = 1 } | Out-String\n\"[$d]\"\n$e = 'x', 'y' | Out-String -Stream\n$e.Count\n\"[$('x' | Out-String -NoNewline)]\"",
        "[x\n]\n[1\n2\n]\n[]\n[\nA\n-\n1\n\n]\n2\n[x]\n",
    );
}

/// A path cmdlet given no path takes each item piped to it as its path, as pwsh binds them (2026-12-11: `$dir |
/// Get-ChildItem -Directory` listed the folder the script was in, and a script walking folders never ended).
#[test]
fn paths_piped_to_path_cmdlets_are_their_paths() {
    ran_as_pwsh(
        concat!(
            "New-Item -ItemType Directory a/b | Out-Null\nSet-Content a/b/f.txt 'hi'\n",
            "'a/b/f.txt' | Get-Item | ForEach-Object Name\n'a/b/f.txt', 'nope' | Test-Path\n'a/b' | Split-Path -Leaf\n",
            "'a/b/f.txt' | Resolve-Path | Split-Path -Leaf\n'a/b/f.txt' | Copy-Item -Destination a/g.txt\n",
            "'a/g.txt' | Rename-Item -NewName h.txt\n'a/h.txt' | Move-Item -Destination a/b/\nGet-ChildItem a/b -Name | Sort-Object\n",
            "'a/b/h.txt' | Remove-Item\nGet-ChildItem a/b -Name\n'a' | Join-Path -ChildPath 'z'\nGet-Item a/b/f.txt | Get-Content\n",
            "'a' | Get-ChildItem -Directory | ForEach-Object Name\n@() | Get-ChildItem | Measure-Object | ForEach-Object Count\n",
            "'a/b' | Set-Location; Split-Path -Leaf (Get-Location)",
        ),
        "f.txt\nTrue\nFalse\nb\nf.txt\nf.txt\nh.txt\nf.txt\na/z\nhi\nb\n0\nb\n",
    );
}

/// On Linux and macOS a Windows path's drive (`C:`) is one the computer doesn't have: the path cmdlets fail with
/// pwsh's "Cannot find drive" (2026-12-11: a script's `New-Item C:\Backup` made a folder named `C:` where it ran),
/// Test-Path says False, and Join-Path and Split-Path write `\` as `/`. A missing path is named as pwsh names it, and
/// a failed command's error is its message alone, caught or taken with 2>&1. (The drive is Q:, which a Windows computer
/// running the tests doesn't have, and the real folder in a message is read with `/`, as pwsh on Linux wrote it)
#[test]
fn windows_drives_and_missing_paths_fail_as_pwsh_says() {
    ran_as_pwsh(
        concat!(
            "Test-Path 'Q:\\x'\nTest-Path 'Q:\\x' -PathType Leaf\nJoin-Path 'a\\b' 'c\\d'\nSplit-Path 'a\\b\\c'\nJoin-Path 'a' 'Q:\\x'\n",
            "$here = (Get-Location).Path\n",
            "foreach ($c in @({ Join-Path 'Q:\\x' 'y' -ErrorAction Stop }, { Set-Location 'Q:\\x' -ErrorAction Stop }, { Get-Content 'Q:\\x' -ErrorAction Stop }, { New-Item -ItemType Directory 'Q:\\x' -ErrorAction Stop }, { Get-Content nope.txt -ErrorAction Stop }, { Set-Location nope -ErrorAction Stop }, { Remove-Item nope.txt -ErrorAction Stop }, { Get-ChildItem nope -ErrorAction Stop })) {\n",
            "    try { & $c } catch { $_.Exception.Message.Replace($here, 'HERE').Replace('\\', '/') }\n}\n",
            "Get-Content nope.txt 2>&1 | ForEach-Object { \"$_\".Replace($here, 'HERE').Replace('\\', '/') }\nTest-Path 'Q:'\n(Get-ChildItem -Name).Count",
        ),
        concat!(
            "False\nFalse\na/b/c/d\na/b\na/Q:/x\n",
            "Cannot find drive. A drive with the name 'Q' does not exist.\nCannot find drive. A drive with the name 'Q' does not exist.\n",
            "Cannot find drive. A drive with the name 'Q' does not exist.\nCannot find drive. A drive with the name 'Q' does not exist.\n",
            "Cannot find path 'HERE/nope.txt' because it does not exist.\nCannot find path 'HERE/nope' because it does not exist.\n",
            "Cannot find path 'HERE/nope.txt' because it does not exist.\nCannot find path 'HERE/nope' because it does not exist.\n",
            "Cannot find path 'HERE/nope.txt' because it does not exist.\nFalse\n1\n",
        ),
    );
}

/// `dotnet` in a script is .NET's own program, not one of proxsh's commands (2026-12-11: `dotnet build` in a
/// translated script ran proxsh's `dotnet`, which said it had no command 'build').
#[test]
fn dotnet_runs_the_dotnet_program() {
    assert!(crate::builtins::find("dotnet").is_none());
    assert_eq!(t("dotnet build -c Release x.sln"), "dotnet build -c Release x.sln\n");
    let dir = temp_dir("dotnet-program");
    std::fs::write(dir.join("script.ps1"), "dotnet build -c Release\n\"code $LASTEXITCODE\"").unwrap();
    let system = crate::testing::programs().with("dotnet", |spawn, _, out, _| {
        let _ = writeln!(out, "dotnet {}", spawn.args.join("|"));
        0
    });
    let (mut shell, out, err) = shell_in(&dir, system);
    shell.run_source("./script.ps1");
    assert_eq!((out.text().as_str(), err.text().as_str()), ("dotnet build|-c|Release\ncode 0\n", ""));
}

/// A script is read as pwsh reads one: UTF-8 with or without its byte order mark, UTF-16 with its mark, and a byte
/// that isn't UTF-8 read as the character standing for one that can't be (2026-12-11: a script with a Windows-1252
/// character in a comment wasn't run at all).
#[test]
fn scripts_are_read_in_the_encodings_pwsh_reads() {
    let dir = temp_dir("script-encodings");
    let utf16: Vec<u8> = [0xff, 0xfe].into_iter().chain("'utf16'".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let files: [(&str, Vec<u8>); 4] = [
        ("bom.ps1", [&[0xef, 0xbb, 0xbf][..], b"'bom'"].concat()),
        ("utf16.ps1", utf16),
        ("latin.ps1", b"# caf\xe9\n'latin'".to_vec()),
        ("plain.ps1", b"'plain'".to_vec()),
    ];
    for (name, bytes) in &files {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    let (mut shell, out, err) = shell_in(&dir, crate::testing::programs());
    shell.run_source("./bom.ps1; ./utf16.ps1; ./latin.ps1; ./plain.ps1");
    assert_eq!((out.text().as_str(), err.text().as_str()), ("bom\nutf16\nlatin\nplain\n", ""));
}

/// With -NonInteractive nothing is asked for: Read-Host fails as pwsh's does.
#[test]
fn read_host_fails_when_nothing_may_be_asked() {
    let dir = temp_dir("non-interactive");
    std::fs::write(dir.join("script.ps1"), "'before'\n$x = Read-Host 'Name'\n'after'").unwrap();
    let run = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let dir = dir.clone();
        std::thread::spawn(move || {
            let (shell, out, err) = shell_in(&dir, crate::testing::programs());
            let action = crate::cli::action(&args);
            let crate::cli::Action::Script { file, args, powershell } = action else { panic!("a script") };
            let mut shell = shell;
            shell.run_file_as(&dir.join(file), args, powershell);
            (out.text(), err.text())
        })
        .join()
        .unwrap()
    };
    let (out, err) = run(&["-NonInteractive", "-File", "script.ps1"]);
    assert_eq!(out, "before\n");
    assert!(err.contains("PowerShell is in NonInteractive mode. Read and Prompt functionality is not available."), "{err}");
}

/// `++` and `--` inside a value step the variable, giving its value before (`$a[$i++]`) or after (`$a[++$i]`); in a
/// function, stepping the script's variable makes the function's own, as PowerShell does. `$x ++` with a space is a
/// statement too, and a member named by digits (`.204`) is read by its name.
#[test]
fn steps_inside_values_and_other_forms_real_scripts_write() {
    ran_as_pwsh(
        concat!(
            "$i = 0\n$b = 10, 20, 30\n$b[$i++]\n$b[$i++]\n$b[--$i]\n$i\n$h = @{ c = 1 }\n$x = $h.c--\n\"$x $($h.c)\"\n",
            "function f { $y = $i++; \"$y $i\" }\nf\n$i\n$n = 1; $n ++; $n\n$z = [int]!$global:?; $z\n",
            "$a = 1..5\n$a.Where{ $_ -gt 3 } -join ','\n$a.ForEach{ $_ * 2 } -join ','\n[int]!$false\n",
            "$r = '{\"responses\":{\"204\":\"none\",\"200\":\"ok\"}}' | ConvertFrom-Json\n$r.responses.204\n$r.responses.'200'",
        ),
        "10\n20\n20\n1\n1 0\n1 2\n1\n2\n0\n4,5\n2,4,6,8,10\n1\nnone\nok\n",
    );
}

/// A class whose properties and methods are all static, as the Opyn scripts' are: each property the script's own,
/// set and read from anywhere, each method putting out only what it returns (Write-Host still writes).
#[test]
fn static_classes_run_as_pwsh_runs_them() {
    ran_as_pwsh(
        concat!(
            "class Db {\n    # its settings\n    static [string] $Name\n    static [string] $Port = 5432\n    static [int] $Count = 0\n\n",
            "    static [string] Describe([string]$action) {\n        'dropped output'\n        Write-Host \"describing $action\"\n",
            "        [Db]::Count++\n        return \"$action on $([Db]::Name):$([Db]::Port)\"\n    }\n\n",
            "    static [void] Init([string]$name, $suffix) {\n        [Db]::Name = $name + $suffix\n        [Db]::Count += 10\n",
            "        'also dropped'\n        1..2 | ForEach-Object { \"dropped $_\" }\n    }\n\n",
            "    static [bool] Ready() {\n        if ([Db]::Name) { return $true }\n        return $false\n    }\n\n",
            "    static [string[]] Parts() {\n        $parts = @([Db]::Name, [Db]::Port) | ForEach-Object { \"<$_>\" }\n        return $parts\n    }\n}\n",
            "[Db]::Ready()\n[Db]::Init('iris', '-db')\n[Db]::Ready()\n$d = [Db]::Describe('backup')\n\"[$d]\"\n[Db]::Count\n",
            "[Db]::Port.GetType().Name\n[Db]::Parts() -join ' '",
        ),
        "False\nTrue\ndescribing backup\n[backup on iris-db:5432]\n11\nString\n<iris-db> <5432>\n",
    );
    // (A class with an instance's members isn't translated: it fails where it's defined)
    let (out, err) = ran_ps1("'before'\nclass Point { [int] $X; Point() { $this.X = 1 } }\n'after'");
    assert_eq!(out, "before\n");
    assert!(err.contains("the class Point (only a class whose properties and methods are all static is) isn't translated"), "{err}");
}

/// What pwsh reads that isn't translated is read too, failing only where it's reached: a try's several catch blocks
/// and a type's own members.
#[test]
fn what_is_read_but_not_translated_fails_where_it_is_reached() {
    let (out, err) = ran_ps1("'before'\ntry { 1 } catch [System.IO.IOException] { 'io' } catch { 'any' }\n'after'");
    assert_eq!(out, "before\n");
    assert!(err.contains("more than one catch block isn't translated"), "{err}");
    let (out, err) = ran_ps1("if ($false) { [System.String].Name }\n'ran'");
    assert_eq!(out, "ran\n");
    assert!(err.contains("line 1: the type [System.String] as a value isn't translated\nproxsh: pwsh isn't available") && !err.contains("Error"), "{err}");
}

/// A PowerShell script that can't be run exits as `pwsh -File` does: 64 when there's no such file, 1 when it can't
/// be read (a Proxy Terminal script stays at 2).
#[test]
fn a_script_that_cant_run_exits_as_pwsh_does() {
    let dir = temp_dir("exit-codes");
    std::fs::write(dir.join("bad.ps1"), "for /d %d in (x) do x").unwrap();
    std::fs::write(dir.join("bad.proxsh"), "echo (").unwrap();
    let (mut shell, _, err) = shell_in(&dir, crate::testing::programs());
    let codes = [
        shell.run_file_as(&dir.join("missing.ps1"), vec![], true),
        shell.run_file_as(&dir.join("bad.ps1"), vec![], true),
        shell.run_file_as(&dir.join("bad.proxsh"), vec![], false),
    ];
    assert_eq!(codes, [64, 1, 2], "{}", err.text());
}

/// A web request that fails stops a translated script where a catch takes it, with .NET's reason, as
/// Invoke-RestMethod's and Invoke-WebRequest's errors do (2026-12-11: a script's catch for a site it couldn't reach
/// never ran, and it went on without the data).
#[test]
fn a_failed_web_request_is_caught_as_pwsh_catches_it() {
    let dir = temp_dir("web-failures");
    let script = concat!(
        "foreach ($url in 'https://nowhere.test/x', 'http://127.0.0.1:1/x', 'https://site.test/missing') {\n",
        "    try { Invoke-RestMethod -Uri $url; 'fetched' } catch { \"caught: $($_.Exception.Message)\" }\n}\n",
        "try { Invoke-WebRequest https://nowhere.test/ | Out-Null } catch { 'caught again' }",
    );
    std::fs::write(dir.join("script.ps1"), script).unwrap();
    let system = crate::testing::programs().with("curl", |spawn, _, out, err| {
        let url = crate::testing::curl_words(&spawn.args).last().cloned().unwrap_or_default();
        if url.contains("nowhere") {
            let _ = write!(err, "curl: (6) Could not resolve host: nowhere.test");
            6
        } else if url.contains("127.0.0.1") {
            let _ = write!(err, "curl: (7) Failed to connect to 127.0.0.1 port 1: Connection refused");
            7
        } else {
            let _ = write!(out, "HTTP/2 404\r\n\r\nnot here");
            0
        }
    });
    let (mut shell, out, err) = shell_in(&dir, system);
    shell.run_source("./script.ps1");
    assert_eq!(
        (out.text().as_str(), err.text().as_str()),
        ("caught: Name or service not known (nowhere.test:443)\ncaught: Connection refused (127.0.0.1:1)\ncaught: Response status code does not indicate success: 404 (Not Found).\ncaught again\n", "")
    );
}

/// `$Host` is PowerShell's host: its window's title set and read back, and ReadKey failing as pwsh's does with no
/// terminal to read ("Press any key to continue..." in a script run by a program).
#[test]
fn the_host_is_powershells() {
    ran_as_pwsh(
        "$Host.UI.RawUI.WindowTitle = \"Hello\"\n\"x\"\n$Host.UI.RawUI.WindowTitle\n$Host.Name\ntry { $null = $Host.UI.RawUI.ReadKey(\"NoEcho,IncludeKeyDown\") } catch { \"caught: $($_.Exception.Message)\" }",
        "x\nHello\nConsoleHost\ncaught: Exception calling \"ReadKey\" with \"1\" argument(s): \"Cannot read keys when either application does not have a console or when console input has been redirected. Try Console.Read.\"\n",
    );
}

/// A failure that stops the script (-ErrorAction Stop) isn't redirected, as pwsh's terminating errors aren't: a catch
/// takes it through `*>&1` and `2>$null` (2026-12-11: a sync script's `Set-Location -ErrorAction Stop` in a block
/// run with `*>&1` was put out as a line, and the script went on to run git in the wrong folder). One that doesn't
/// stop it is still redirected.
#[test]
fn a_stopping_failure_is_never_redirected() {
    ran_as_pwsh(
        concat!(
            "function Work { 'start'; Set-Location 'nope-folder' -ErrorAction Stop; 'never' }\n",
            "try { & { Work } *>&1 | ForEach-Object { \"got: $_\" } } catch { \"caught: $($_.Exception.Message.Replace((Get-Location).Path, 'HERE').Replace('\\', '/'))\" }\n",
            "try { Get-Content nope.txt -ErrorAction Stop 2>$null; 'never' } catch { 'caught 2' }\n",
            "Get-Content nope.txt 2>$null; 'quiet goes on'\n",
            "$r = Get-Content nope.txt 2>&1; \"record: $($r.ToString().Replace((Get-Location).Path, 'HERE').Replace('\\', '/'))\"",
        ),
        "got: start\ncaught: Cannot find path 'HERE/nope-folder' because it does not exist.\ncaught 2\nquiet goes on\nrecord: Cannot find path 'HERE/nope.txt' because it does not exist.\n",
    );
}

/// A null or empty path is refused as pwsh refuses binding it, where it was left out and the command ran as if given
/// none (2026-12-11: `Set-Content -Path $null` wrote to the script's folder); Set-Location $null goes home, and
/// Get-ChildItem $null lists the folder, as pwsh's do.
#[test]
fn null_paths_are_refused_as_pwsh_refuses_them() {
    ran_as_pwsh(
        concat!(
            "Set-Content a.txt 'a'\n",
            "foreach ($c in @({ Set-Content -Path $null -Value x }, { Get-Content $null }, { Get-Content \"\" }, { Set-Location $null; (Get-Location).Path -eq $HOME }, { Remove-Item $null }, { Join-Path $null x }, { New-Item -ItemType Directory -Path $null }, { Copy-Item $null b.txt }, { Get-Item $null })) {\n",
            "    try { $r = & $c; \"ok [$r]\" } catch { \"caught: $($_.Exception.Message)\" }\n}\n",
        ),
        concat!(
            "caught: Cannot bind argument to parameter 'Path' because it is null.\ncaught: Cannot bind argument to parameter 'Path' because it is null.\n",
            "caught: Cannot bind argument to parameter 'Path' because it is an empty string.\nok [True]\n",
            "caught: Cannot bind argument to parameter 'Path' because it is null.\ncaught: Cannot bind argument to parameter 'Path' because it is null.\n",
            "caught: Cannot bind argument to parameter 'Path' because it is null.\ncaught: Cannot bind argument to parameter 'Path' because it is null.\n",
            "caught: Cannot bind argument to parameter 'Path' because it is null.\n",
        ),
    );
}

/// Get-Location and $PWD give PowerShell's PathInfo: shown as a table of its Path, written as its path in text, with
/// its Path, Drive and Provider (2026-12-11: a script's `Get-Location | Out-String` had no table).
#[test]
fn the_location_is_a_path_info() {
    ran_as_pwsh(
        concat!(
            "New-Item -ItemType Directory here | Out-Null\nSet-Location here\n$p = Get-Location\n\"[$(Split-Path -Leaf $p)]\"\n",
            "$p.Path -eq $PWD.Path\nSplit-Path -Leaf $PWD\nSplit-Path -Leaf (Join-Path (Get-Location) 'x')\n",
            "$mypath = Get-Location | Out-String\n($mypath -split \"`n\").Count\n($mypath -split \"`n\")[1..2] -join '|'\n",
            "\"$($PWD.Drive.Name) $($PWD.Provider.Name)\"\nSplit-Path -Leaf (Get-Location).ToString()",
        ),
        "[here]\nTrue\nhere\nx\n6\nPath|----\n/ FileSystem\nhere\n",
    );
}

/// Values written to a file with `>`, `>>` or Out-File are written as pwsh shows them (objects as tables), where
/// Set-Content writes their text (2026-12-11: `[pscustomobject]@{A=1} > o.txt` wrote Proxy Terminal's `{A: 1}`).
#[test]
fn values_written_to_files_are_shown_as_pwsh_shows_them() {
    ran_as_pwsh(
        concat!(
            "Get-Location > here.txt\n(Get-Content here.txt)[1..2] -join '|'\n[pscustomobject]@{A=1} > o.txt\n'x', 2 >> o.txt\n",
            "@{ k = 'v' } >> o.txt\nGet-Content o.txt\n[pscustomobject]@{B=2} | Out-File p.txt\nGet-Content p.txt\n",
            "'plain' | Out-File q.txt\nGet-Content q.txt\n[pscustomobject]@{C=3} | Set-Content r.txt\nGet-Content r.txt",
        ),
        "Path|----\n\nA\n-\n1\n\nx\n2\n\nName                           Value\n----                           -----\nk                              v\n\n\nB\n-\n2\n\nplain\n@{C=3}\n",
    );
}

/// Set-Content and Add-Content with -NoNewline write their values one after another, with no line between.
#[test]
fn values_written_without_new_lines_run_together() {
    ran_as_pwsh(
        "Set-Content nn.txt -Value 'a','b' -NoNewline\n(Get-Content nn.txt -Raw).Length\n'c','d' | Add-Content nn.txt -NoNewline\nGet-Content nn.txt -Raw",
        "2\nabcd\n",
    );
}

/// .NET's Stopwatch, as the benchmarks and build scripts time their work with it: started, stopped, restarted and
/// reset where it's held, its time read as it is now.
#[test]
fn stopwatches_time_as_dotnets_do() {
    ran_as_pwsh(
        concat!(
            "$sw = [System.Diagnostics.Stopwatch]::StartNew()\nStart-Sleep -Milliseconds 120\n$sw.IsRunning\n$sw.Stop()\n",
            "$a = $sw.ElapsedMilliseconds\n$a -ge 100 -and $a -lt 1000\nStart-Sleep -Milliseconds 50\n$sw.ElapsedMilliseconds -eq $a\n",
            "$sw.Elapsed.TotalMilliseconds -ge 100\n$sw.IsRunning\n$sw.Restart()\n$sw.ElapsedMilliseconds -lt 50\n",
            "$w2 = [Diagnostics.Stopwatch]::new()\n$w2.IsRunning\n$w2.Start(); $w2.Reset(); $w2.ElapsedMilliseconds",
        ),
        "True\nTrue\nTrue\nTrue\nFalse\nTrue\nFalse\n0\n",
    );
}

/// A script named without its .ps1 runs, as pwsh finds `./tools/build` for tools/build.ps1 (2026-12-11: a script
/// running its others so said "command not found" for each).
#[test]
fn a_script_named_without_its_extension_runs() {
    ran_as_pwsh(
        "New-Item -ItemType Directory tools | Out-Null\nSet-Content tools/build.ps1 \"'tool ran'`n`\"args: `$args`\"\"\n./tools/build a b\n& ./tools/build c",
        "tool ran\nargs: a b\ntool ran\nargs: c\n",
    );
}

/// Format-Table lays out the items it was given in columns as wide as their widest cell (named properties only when
/// named, the header left out with -HideTableHeaders), and Format-List as `Name : value` lists, as pwsh shows them
/// (2026-12-11: they passed their values on, so a six-property object was shown as a list).
#[test]
fn format_table_and_format_list_lay_out_as_pwsh_does() {
    ran_as_pwsh(
        concat!(
            "$d = @([pscustomobject]@{Language=\"Rust\";Files=109;Code=\"19,547\";Comments=\"1,324\";Blanks=\"1,615\";Total=\"22,486\"}, [pscustomobject]@{Language=\"WebGPU Shader\";Files=33;Code=\"6,373\";Comments=\"498\";Blanks=\"1,286\";Total=\"8,157\"})\n",
            "$d | Format-Table -AutoSize\n$d | Format-Table Language, Files\n$d | Format-List Language, Code\n[pscustomobject]@{A=1;B=2} | Format-List\n'after'\n",
            "($d | Format-Table -AutoSize | Out-String).Length -gt 50\n$d | ft Language -HideTableHeaders",
        ),
        concat!(
            "\nLanguage      Files Code   Comments Blanks Total\n--------      ----- ----   -------- ------ -----\n",
            "Rust            109 19,547 1,324    1,615  22,486\nWebGPU Shader    33 6,373  498      1,286  8,157\n\n",
            "\nLanguage      Files\n--------      -----\nRust            109\nWebGPU Shader    33\n\n",
            "\nLanguage : Rust\nCode     : 19,547\n\nLanguage : WebGPU Shader\nCode     : 6,373\n\n",
            "\nA : 1\nB : 2\n\nafter\nTrue\n\nRust\nWebGPU Shader\n\n",
        ),
    );
}

/// Out-String lays out to its -Width (80 when not given), cutting a table's row at the whole width and keeping a
/// list's values whole, as pwsh's does (2026-12-11: a report's `Format-Table -AutoSize | Out-String -Width 200` was
/// cut at 80).
#[test]
fn out_string_lays_out_to_its_width() {
    ran_as_pwsh(
        concat!(
            "$o = [pscustomobject]@{ Name = 'a' * 50; Other = 'b' * 50 }\n",
            "($o | Format-Table -AutoSize | Out-String -Width 200).Split(\"`n\")[3].Length\n($o | Format-Table -AutoSize | Out-String).Split(\"`n\")[3].Length\n",
            "($o | Out-String -Width 120).Split(\"`n\")[3].Length\n($o | Out-String).Split(\"`n\")[3].Length\n",
            "$l = [pscustomobject]@{ A = 1; B = 2; C = 3; D = 4; E = 'x ' * 60 }\n($l | Out-String).Split(\"`n\") | ForEach-Object { $_.Length }",
        ),
        "101\n80\n101\n80\n0\n5\n5\n5\n5\n124\n0\n0\n",
    );
}

/// A text written whole (WriteAllText, Set-Content -NoNewline) keeps its own last line end: only the one a command
/// adds is left out (2026-12-11: WriteAllText of "a`n" wrote "a").
#[test]
fn a_text_written_whole_keeps_its_own_line_end() {
    ran_as_pwsh(
        concat!(
            "[IO.File]::WriteAllText(\"$PWD/w1\", \"a`n\"); [IO.File]::ReadAllText(\"$PWD/w1\").Length\n",
            "function Write-File([string]$Path, [string]$Text) { [System.IO.File]::WriteAllText(\"$PWD/$Path\", $Text) }\n",
            "Write-File w2 \"[workspace]`nmembers`n\"; [IO.File]::ReadAllText(\"$PWD/w2\").Length\n",
            "Set-Content w3 \"b`n\" -NoNewline; [IO.File]::ReadAllText(\"$PWD/w3\").Length\n",
            "\"c`nd`n\".Trim() | Set-Content w4; [IO.File]::ReadAllText(\"$PWD/w4\").Length",
        ),
        "2\n20\n2\n4\n",
    );
}

/// A table too wide for the screen leaves out the columns starting past its edge, a column alone as wide as the
/// screen, and cuts a column that starts on it, as pwsh lays it out (2026-12-11: a script's result object with one
/// long property was shown with every column, the header padded far past the screen).
#[test]
fn a_table_too_wide_leaves_out_the_columns_past_the_screen() {
    ran_as_pwsh(
        concat!(
            "$o = [pscustomobject]@{ Packages = 'p' * 120; PublishIds = 'x'; Irisv = 'y' }\n$l = ($o | Out-String).Split(\"`n\")\n",
            "$l[1].TrimEnd()\n$l[2].TrimEnd()\n$l[3].Length\n",
            "$t = [pscustomobject]@{ A = 'a' * 70; B = 'b'; C = 'c' }\n(($t | Out-String).Split(\"`n\")[1] -split ' +' | Where-Object { $_ }) -join ','",
        ),
        "Packages\n--------\n80\nA,B,C\n",
    );
}

/// A parameter taking the pipeline holds the last item piped in a function with no process block, as pwsh binds it
/// (2026-12-11: a script's `$keyvalues | Get-KeyValues` ran with its parameter empty), and Get-Member names an
/// object's properties.
#[test]
fn a_pipeline_parameter_holds_what_was_piped() {
    ran_as_pwsh(
        concat!(
            "$o = ConvertFrom-Json '{\"A\": \"1\", \"B\": \"2\"}'\n",
            "function K { [CmdletBinding()] Param([Parameter(Mandatory=$True, ValueFromPipeline=$True)][PSCustomObject]$obj) $obj | Get-Member -MemberType NoteProperty | ForEach-Object { \"$($_.Name)=$($obj.\"$($_.Name)\")\" } }\n",
            "$o | K\nfunction L { Param([Parameter(ValueFromPipeline)]$obj) \"got $obj\" }\n1, 2 | L\nL 5",
        ),
        "A=1\nB=2\ngot 2\ngot 5\n",
    );
}

/// `. name` runs in its own scope what pwsh finds by that name: a script by its path or on the PATH, with its .ps1 or
/// without, or a function; never a script in the current folder by its name alone (2026-12-14: `. opynmin` said "No such
/// file or directory", as only a whole path was read). Get-Command finds a script named without its .ps1 too.
#[test]
fn dot_sourcing_finds_what_a_command_named_so_runs() {
    ran_as_pwsh(
        concat!(
            "New-Item -ItemType Directory tools, on-path | Out-Null\n",
            "Set-Content tools/lib.ps1 \"`$from = `\"lib `$args`\"`nfunction Hi { 'hi ' + `$from }\"\n",
            "Set-Content on-path/onpath.ps1 \"`$from = `\"path `$args`\"\"\n",
            "Set-Content here.ps1 \"'never'\"\n",
            "$env:PATH = \"on-path\" + [IO.Path]::PathSeparator + $env:PATH\n",
            ". ./tools/lib a b\n",
            "$from\n",
            "Hi\n",
            ". \"$PSScriptRoot/tools/lib\" c\n",
            "$from\n",
            "onpath x\n",
            "\"still $from\"\n",
            ". onpath 1 2\n",
            "$from\n",
            ". onpath.ps1 3\n",
            "$from\n",
            "$name = 'onpath'\n",
            ". $name 4\n",
            "$from\n",
            "function Dot($p, $q = 5) { $seen = \"p=$p q=$q args=$args\"; $seen }\n",
            "function Outer { . Dot 1 2 3; \"$seen p=$p args=$args\" }\n",
            "Outer x y\n",
            "\"[$seen]\"\n",
            "try { . here } catch { ($_.Exception.Message -split \"`n\")[0] }\n",
            "$found = Get-Command onpath\n",
            "\"$($found.Name) $($found.CommandType) $($found.Source.Replace(\"\\\", \"/\") -like \"*on-path/onpath.ps1\")\"\n",
            "[bool](Get-Command here -ErrorAction SilentlyContinue)",
        ),
        concat!(
            "lib a b\n",
            "hi lib a b\n",
            "lib c\n",
            "still lib c\n",
            "path 1 2\n",
            "path 3\n",
            "path 4\n",
            "p=1 q=2 args=3\n",
            "p=1 q=2 args=3 p=1 args=x y\n",
            "[]\n",
            "The term 'here' is not recognized as a name of a cmdlet, function, script file, or executable program.\n",
            "onpath.ps1 ExternalScript True\n",
            "False\n",
        ),
    );
}

/// What no parameter takes goes, in the order written, to $args or the ValueFromRemainingArguments parameter (which
/// had only the first), a `-name` with its value; @args passes `-c:5` on to the parameter it names; and only a word
/// written as a parameter names one, so `'-c'` and `--name` are values (2026-12-14).
#[test]
fn arguments_no_parameter_takes_stay_in_order_for_args_and_the_rest() {
    ran_as_pwsh(
        concat!(
            "function Tool($name, $c) { \"name=$name c=$c rest=$($args -join '|')\" }\n",
            "function Wrap { Tool @args }\n",
            "Wrap -c:5 run -q:3 x\n",
            "Wrap -c 5 -q 3 run\n",
            "Tool -q 3 run\n",
            "Tool run --name foo\n",
            "Tool '-c' 3\n",
            "$dash = '-c'\n",
            "Tool $dash 4\n",
            "function All([Parameter(ValueFromRemainingArguments)]$rest) { \"$($rest.Count): $($rest -join '|')\" }\n",
            "All build -m:2 '-m:2' -c Release --no-restore\n",
            "All\n",
            "All one\n",
            "All (1, 2)\n",
            "function Some { param([string]$Name, [switch]$Q, [Parameter(Mandatory, ValueFromRemainingArguments = $true)][string[]]$More) \"$Name|$Q|$($More -join ',')\" }\n",
            "Some a b c -Q d\n",
            "Some -More x, y -Name z",
        ),
        concat!(
            "name=run c=5 rest=-q:|3|x\n",
            "name=run c=5 rest=-q|3\n",
            "name=run c= rest=-q|3\n",
            "name=run c=--name rest=foo\n",
            "name=-c c=3 rest=\n",
            "name=-c c=4 rest=\n",
            "7: build|-m:|2|-m:2|-c|Release|--no-restore\n",
            "0: \n",
            "1: one\n",
            "2: 1|2\n",
            "a|True|b,c,d\n",
            "z|False|x,y\n",
        ),
    );
}

/// `-name:value` written to a program reaches it in one piece, a list variable once for each item and null not at all;
/// `-name: value` is two.
#[test]
fn a_name_and_value_joined_by_a_colon_reach_a_program_as_one() {
    ran_as_pwsh(
        "$n = 3\n$l = 1, 2\ngit -m:2 -a:$n -b:$l -c:1,2 -p:X=1,2 -v:$null -s:$true\ngit '-q:' 4\ngit -k: 5\n$exe = 'git'; & $exe -m:2 -b:$l -v:$null -s:$true",
        "git -m:2 -a:3 -b:1 -b:2 -c:1,2 -p:X=1,2 -s:True\ngit -q: 4\ngit -k: 5\ngit -m:2 -b:1 -b:2 -s:True\n",
    );
}

/// A function passes its arguments to a program with @args as pwsh does, which loses the name of a bare `-m:2`: a
/// script that only works with it kept works in Proxy Terminal and not in PowerShell (2026-12-15, undoing
/// 2026-12-14's). Written in quotes, or passed on as $args, it's kept.
#[test]
fn a_function_passes_its_arguments_to_a_program_as_pwsh_does() {
    ran_as_pwsh(
        concat!(
            "function A { git @args }\nfunction B { git $args }\nfunction C { $all = @('x') + $args; git @all }\nfunction D { A @args }\n",
            "function E { param([Parameter(ValueFromRemainingArguments)]$rest) git @rest }\n",
            "foreach ($f in 'A', 'B', 'C', 'D', 'E') { & $f run -m:2 b; & $f '-m:2' -c Release '-k:' 1; & $f -s:$true -n:$null -l:(1, 2) z }\n",
            "A -m:2 -c:$null\n",
            "$q = @('-m:', '2'); git @q\n",
            "$l = 1, (2, 3), $null, 4; git $l",
        ),
        concat!(
            "git run 2 b\ngit -m:2 -c Release -k: 1\ngit True 1 2 z\n",
            "git run -m: 2 b\ngit -m:2 -c Release -k: 1\ngit -s: True -n: -l: 1 2 z\n",
            "git x run 2 b\ngit x -m:2 -c Release -k: 1\ngit x True 1 2 z\n",
            "git run 2 b\ngit -m:2 -c Release -k: 1\ngit True 1 2 z\n",
            "git run -m: 2 b\ngit -m:2 -c Release -k: 1\ngit -s: True -n: -l: 1 2 z\n",
            "git 2\ngit -m: 2\ngit 1 2 3 4\n",
        ),
    );
}

/// 2026-12-15: a hashtable given with @name had its true values given as a name alone, so the next one was taken for
/// it, and its false ones left out; and '-c' in quotes or an array named a parameter, which only $args' names do.
#[test]
fn what_is_splatted_is_bound_as_pwsh_binds_it() {
    ran_as_pwsh(
        concat!(
            "function T { param($Name, $c, [switch]$Q) \"name=$Name c=$c q=$Q bound=$($PSBoundParameters.Keys -join ',') args=$($args -join '|')\" }\n",
            "$h = @{ c = $true }; T @h 5\n",
            "$h = [ordered]@{ Q = $false; c = $false; zed = 3 }; T @h\n",
            "$a = '-c', '5', 'x'; T @a\n",
            "function W { T @args }\n",
            "W '-c' 5 x\nW -c 5 x\nW -Q:$false n\nW -c:5 -z:3 k\n",
            "function P { $x = $args | Where-Object { $_ }; T @x; $y = @($args[0], $args[1]); T @y }\nP -c 5 x\n",
            "$h = [ordered]@{ a = 1; b = $true; c = $false; d = 'x y'; e = 1, 2; f = $null }; git @h\n",
            "$s = { param($c, [switch]$q) \"c=$c q=$q a=$($args -join '|')\" }; & $s -c 1 -y:2\n",
        ),
        concat!(
            "name=5 c=True q=False bound=c,Name args=\n",
            "name= c=False q=False bound=Q,c args=-zed:|3\n",
            "name=-c c=5 q=False bound=Name,c args=x\n",
            "name=-c c=5 q=False bound=Name,c args=x\n",
            "name=x c=5 q=False bound=c,Name args=\n",
            "name=False c=n q=True bound=Q,Name,c args=\n",
            "name=k c=5 q=False bound=c,Name args=-z:|3\n",
            "name=x c=5 q=False bound=c,Name args=\nname= c=5 q=False bound=c args=\n",
            "git -a:1 -b:True -c:False -d:x y -e:1 -e:2\n",
            "c=1 q=False a=-y:|2\n",
        ),
    );
}

/// 2026-12-15: $PSBoundParameters left out the parameters every [CmdletBinding()] function has, so a script reading
/// its ['Debug'] never saw -Debug; they couldn't be shortened, and a parameter given twice kept the last.
#[test]
fn the_parameters_every_advanced_function_has_are_bound() {
    ran_as_pwsh(
        concat!(
            "function A { [CmdletBinding()] param($x, [switch]$S) \"$($PSBoundParameters.Keys -join ',')|$($PSBoundParameters['Debug'])|$($PSBoundParameters['ErrorAction'])\" }\n",
            "A -Debug\nA 1 -vb\nA -ErrorAction Stop 2 -S\nA -Debug:$false\nA -deb -errora Stop\n",
            "function B { [CmdletBinding()] param($x, [switch]$S) A @PSBoundParameters }\nB -Debug 3 -S\n",
            "foreach ($b in { A -e x }, { A -x 1 -x 2 }, { A -x }) { try { & $b } catch { \"$_\" } }\n",
        ),
        concat!(
            "Debug|True|\nVerbose,x||\nErrorAction,S,x||Stop\nDebug|False|\nDebug,ErrorAction|True|Stop\nDebug,S,x|True|\n",
            "Parameter cannot be processed because the parameter name 'e' is ambiguous. Possible matches include: -ErrorAction -ErrorVariable.\n",
            "Cannot bind parameter because parameter 'x' is specified more than once. To provide multiple values to parameters that can accept multiple values, use the array syntax. For example, \"-parameter value1,value2,value3\".\n",
            "Missing an argument for parameter 'x'. Specify a parameter of type 'System.Object' and try again.\n",
        ),
    );
}

/// 2026-12-15: a parameter named as one of Proxy Terminal's own variables (`$Env`, `$OS`) wasn't given its value when
/// a script, a block or a splatted map named it, and `@PSBoundParameters` passed on nothing.
#[test]
fn parameters_given_are_bound_and_passed_on_by_the_names_the_script_wrote() {
    ran_as_pwsh(
        concat!(
            "function F { param($Env, [Parameter(Mandatory)]$Arch) \"F $Env $Arch $($PSBoundParameters.Keys -join ',') $($PSBoundParameters.ContainsKey('Env')) $($PSBoundParameters['Env'])\" }\n",
            "F -Env dev -Arch x\n",
            "F -Arch:y -Env:z\n",
            "$h = @{ Env = 'sp' }\n",
            "F -Arch q @h\n",
            "function G { param($Env, $Arch) F @PSBoundParameters }\n",
            "G -Env e2 -Arch a2\n",
            "$b = { param($Os) \"b $Os\" }\n",
            "& $b -Os mac\n",
            "function Inner { param($Name, [switch]$DryRun, $Other) \"inner $Name $DryRun [$Other]\" }\n",
            "function Outer { param($Other, $Name, [switch]$DryRun) $PSBoundParameters.Keys -join ','; [void]$PSBoundParameters.Remove('Name'); $PSBoundParameters['Other'] = 'set'; Inner @PSBoundParameters }\n",
            "Outer -DryRun -Name N 5\n",
            "function P { param([Parameter(ValueFromPipeline)]$Item, $Tag) process { \"$Item $Tag $($PSBoundParameters.Keys -join ',')\" } }\n",
            "1, 2 | P -Tag t",
        ),
        concat!(
            "F dev x Env,Arch True dev\n",
            "F z y Arch,Env True z\n",
            "F sp q Arch,Env True sp\n",
            "F e2 a2 Env,Arch True e2\n",
            "b mac\n",
            "DryRun,Name,Other\n",
            "inner  True [set]\n",
            "1 t Tag,Item\n",
            "2 t Tag,Item\n",
        ),
    );
    let dir = temp_dir("translated");
    std::fs::write(dir.join("s.ps1"), "param($Env = 'none')\n\"env is $Env\"\n").unwrap();
    let (out, err, _) = crate::testing::run(&dir, "./s.ps1 -Env prod; ./s.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("env is prod\nenv is none\n", ""));
}

/// 2026-12-15: a Position was ignored (`param([Parameter(Position = 0, ValueFromRemainingArguments)]$Targets, $Environment)`
/// gave the first argument to $Environment), an argument no parameter takes was dropped, and an [Alias()] or the start
/// of a name was a value. (pwsh 7.7's output)
#[test]
fn arguments_are_bound_by_position_name_and_alias_as_powershell_binds_them() {
    ran_as_pwsh(
        concat!(
            "function T($label, [scriptblock]$b) { try { \"$label => $(& $b)\" } catch { \"$label !! $($_.Exception.Message)\" } }\n",
            "function A { [CmdletBinding()] param([Parameter(Position = 0, ValueFromRemainingArguments = $true)][string[]]$Targets, [string]$Environment = 'test') \"T=$($Targets -join '|') E=$Environment\" }\n",
            "T a1 { A index admin }\n",
            "T a2 { A index -Environment x admin }\n",
            "T a3 { A }\n",
            "function B { param([Parameter(Position = 1)]$One, [Parameter(Position = 0)]$Two, $Three = \"$One-d\") \"1=$One 2=$Two 3=$Three\" }\n",
            "T b1 { B x y }\n",
            "T b2 { B x y z }\n",
            "T b3 { B x -Three q }\n",
            "function C { [CmdletBinding(PositionalBinding = $false)] param($X, $Y) \"x=$X y=$Y\" }\n",
            "T c1 { C 1 }\n",
            "T c2 { C -X 1 -Y 2 }\n",
            "function D { [CmdletBinding(PositionalBinding = $false)] param([Parameter(Position=0)]$X, $Y) \"x=$X y=$Y\" }\n",
            "T d1 { D 1 }\n",
            "T d2 { D 1 2 }\n",
            "function E { [CmdletBinding()] param($X, [switch]$S, $Y) \"x=$X y=$Y s=$S\" }\n",
            "T e1 { E 1 2 }\n",
            "T e2 { E 1 2 3 }\n",
            "T e3 { E 1 -Nope 3 }\n",
            "function F { param([Parameter(Position=0, ValueFromRemainingArguments)]$R, [Parameter(Position=1)]$P) \"r=$($R -join '|') p=$P\" }\n",
            "T f1 { F a b c }\n",
            "function F2 { param([Parameter(Position=1, ValueFromRemainingArguments)]$R, [Parameter(Position=0)]$P) \"r=$($R -join '|') p=$P\" }\n",
            "T f2 { F2 a b c }\n",
            "function G { param([switch]$S = $true, [Parameter()]$Z) \"s=$S z=$Z\" }\n",
            "T g1 { G 1 }\n",
            "T g2 { G -S:$false 1 }\n",
            "function HX { param([ValidateSet('a','b')]$X, $Y) \"x=$X y=$Y $($args.Count)\" }\n",
            "T h1 { HX a 2 3 }\n",
            "function I($X, $Y) { \"x=$X y=$Y $($args -join '|')\" }\n",
            "T i1 { I 1 2 3 -q 4 }\n",
            "function J { param([Parameter(Position=0)][string]$P, [string]$Q = 'dq') \"p=$P q=$Q\" }\n",
            "T j1 { J one two }\n",
            "function K { param([Parameter(Mandatory, Position=0)][string]$P, [string]$Q) \"p=$P q=$Q\" }\n",
            "function L { param([Parameter(Mandatory)][AllowEmptyString()][string]$P, [Parameter(Mandatory)][string[]]$Q) \"p=$P q=$Q\" }\n",
            "function AA { param([Alias('e', 'envname')][string]$Environment = 'd', [switch]$Network, [Alias('f')][switch]$Force) \"E=$Environment N=$Network F=$Force A=$($args -join '|')\" }\n",
            "T a1 { AA -e x -f }\n",
            "T a2 { AA -EnvName y -Net }\n",
            "T a3 { AA -Env z }\n",
            "T a4 { AA -N -Fo }\n",
            "function AB { param($Path, $Pattern) \"P=$Path T=$Pattern A=$($args -join '|')\" }\n",
            "T b3 { AB -Path x -Patt y }\n",
            "function AC { [CmdletBinding()] param($Name, $X) \"N=$Name X=$X\" }\n",
            "T c1 { AC -Verbose -Name q -ErrorAction Stop }\n",
            "T c2 { AC n -ea SilentlyContinue -WarningAction Ignore -InformationVariable iv }\n",
            "T c3 { AC -WhatIf }\n",
            "T c4 { $h = @{ Name = 's'; X = 3 }; AC @h }\n",
            "T c5 { $h = @{ Nme = 's' }; AC @h }\n",
            "T c6 { AC a -5 }\n",
            "T c7 { AC a '-b' }\n",
            "T c8 { $v = '-X'; AC $v 2 }\n",
            "T c11 { AC -Name: z }\n",
            "T c12 { AC one -Bogus }\n",
            "T c13 { AC a b -Bogus:3 }\n",
            "T c14 { AC --Name b }\n",
            "T c15 { AC a b $null }\n",
            "T c16 { AC -Verbose:$false -Name q }\n",
            "function AD { [CmdletBinding(SupportsShouldProcess)] param($Name) \"N=$Name W=$WhatIfPreference\" }\n",
            "$sb = { [CmdletBinding()] param($A) \"A=$A\" }\n",
            "T s1 { & $sb 1 }\n",
            "T s2 { & $sb 1 2 }\n",
            "function PF { [CmdletBinding()] param([Parameter(ValueFromPipeline)]$I, [Parameter(Position=0)]$T) process { \"$I/$T\" } }\n",
            "T p1 { 1, 2 | PF t }\n",
            "function PN { param([Parameter(Mandatory)]$M, $O) \"M=$M O=$O\" }\n",
            "T n1 { PN 1 2 }\n",
            "T n2 { PN -O 2 }\n",
            "T n3 { PN 1 2 3 }\n",
        ),
        concat!(
            "a1 => T=index|admin E=test\n",
            "a2 => T=index|admin E=x\n",
            "a3 => T= E=test\n",
            "b1 => 1=y 2=x 3=y-d\n",
            "b2 !! A positional parameter cannot be found that accepts argument 'z'.\n",
            "b3 => 1= 2=x 3=q\n",
            "c1 !! A positional parameter cannot be found that accepts argument '1'.\n",
            "c2 => x=1 y=2\n",
            "d1 => x=1 y=\n",
            "d2 !! A positional parameter cannot be found that accepts argument '2'.\n",
            "e1 => x=1 y=2 s=False\n",
            "e2 !! A positional parameter cannot be found that accepts argument '3'.\n",
            "e3 !! A parameter cannot be found that matches parameter name 'Nope'.\n",
            "f1 => r=b|c p=a\n",
            "f2 => r=b|c p=a\n",
            "g1 => s=True z=1\n",
            "g2 => s=False z=1\n",
            "h1 => x=a y=2 1\n",
            "i1 => x=1 y=2 3|-q|4\n",
            "j1 !! A positional parameter cannot be found that accepts argument 'two'.\n",
            "a1 => E=x N=False F=True A=\n",
            "a2 => E=y N=True F=False A=\n",
            "a3 => E=z N=False F=False A=\n",
            "a4 => E=d N=True F=True A=\n",
            "b3 => P=x T=y A=\n",
            "c1 => N=q X=\n",
            "c2 => N=n X=\n",
            "c3 !! A parameter cannot be found that matches parameter name 'WhatIf'.\n",
            "c4 => N=s X=3\n",
            "c5 !! A parameter cannot be found that matches parameter name 'Nme'.\n",
            "c6 => N=a X=-5\n",
            "c7 => N=a X=-b\n",
            "c8 => N=-X X=2\n",
            "c11 => N=z X=\n",
            "c12 !! A parameter cannot be found that matches parameter name 'Bogus'.\n",
            "c13 !! A parameter cannot be found that matches parameter name 'Bogus'.\n",
            "c14 => N=--Name X=b\n",
            "c15 !! A positional parameter cannot be found that accepts argument '$null'.\n",
            "c16 => N=q X=\n",
            "s1 => A=1\n",
            "s2 !! A positional parameter cannot be found that accepts argument '2'.\n",
            "p1 => 1/t 2/t\n",
            "n1 => M=1 O=2\n",
            "n2 !! Cannot process command because of one or more missing mandatory parameters: M.\n",
            "n3 !! A positional parameter cannot be found that accepts argument '3'.\n",
        ),
    );
}

/// 2026-12-15: [ValidateSet()] and the other checks were ignored, so `-Environment bogus` ran the script. (pwsh 7.7's
/// output)
#[test]
fn a_parameters_checks_refuse_what_powershell_refuses() {
    ran_as_pwsh(
        concat!(
            "function T($label, [scriptblock]$b) { try { \"$label => $(& $b)\" } catch { \"$label !! $($_.Exception.Message)\" } }\n",
            "function S { param([ValidateSet('Development','test','prod')][string]$Environment = 'dflt', [ValidateSet('x','y', IgnoreCase = $false)]$C) \"E=$Environment C=$C\" }\n",
            "T s1 { S -Environment bogus }\n",
            "T s2 { S -Environment TEST }\n",
            "T s3 { S }\n",
            "T s4 { S -C X }\n",
            "T s5 { S -C x }\n",
            "T s6 { S -Environment '' }\n",
            "function SA { param([ValidateSet('a','b')][string[]]$L) \"L=$($L -join '|')\" }\n",
            "T sa1 { SA a, b }\n",
            "T sa2 { SA a, z }\n",
            "T sa3 { SA @() }\n",
            "T sa4 { SA $null }\n",
            "function SN { param([ValidateSet(2160, 1440)][int]$N = 2160) \"N=$N\" }\n",
            "T sn1 { SN 1440 }\n",
            "T sn2 { SN 7 }\n",
            "function SE { param([ValidateSet('a','b', ErrorMessage = 'bad {0} of {1}')]$N) \"N=$N\" }\n",
            "T se1 { SE q }\n",
            "function RG { param([ValidateRange(1, 100)][int]$N = 500, [ValidateRange('Positive')]$P, [ValidateRange(0.5, 2)][double]$D) \"N=$N P=$P D=$D\" }\n",
            "T r1 { RG 0 }\n",
            "T r2 { RG 101 }\n",
            "T r3 { RG 100 }\n",
            "T r4 { RG -P 0 }\n",
            "T r5 { RG -D 3 }\n",
            "T r6 { RG }\n",
            "function P { param([ValidatePattern('^[a-z]{2}[^\\]]$')]$S, [ValidatePattern('^A', Options = 'None')]$O) \"S=$S O=$O\" }\n",
            "T p1 { P AB1 }\n",
            "T p2 { P abcd }\n",
            "T p3 { P -O ab }\n",
            "function SC { param([ValidateScript({ $_ -gt 3 })]$N, [ValidateScript({ if ($_ -eq 'x') { throw 'not x' }; $true })]$M, [ValidateScript({ $_ -eq 1 }, ErrorMessage = 'need one, not {0}')]$Q) \"N=$N M=$M Q=$Q\" }\n",
            "T sc1 { SC 4 }\n",
            "T sc2 { SC 2 }\n",
            "T sc3 { SC -M x }\n",
            "T sc4 { SC -Q 2 }\n",
            "function LN { param([ValidateLength(2, 4)][string]$S, [ValidateCount(1, 2)][int[]]$C) \"S=$S C=$C\" }\n",
            "T ln1 { LN a }\n",
            "T ln2 { LN abcde }\n",
            "T ln3 { LN abc }\n",
            "T ln4 { LN -C 1, 2, 3 }\n",
            "T ln5 { LN -C @() }\n",
            "function NN { param([ValidateNotNullOrEmpty()]$S, [ValidateNotNull()]$N, [ValidateNotNullOrWhiteSpace()]$W) \"S=$S N=$N W=$W\" }\n",
            "T nn1 { NN '' }\n",
            "T nn2 { NN $null }\n",
            "T nn3 { NN -N $null }\n",
            "T nn4 { NN -W ' ' }\n",
            "T nn5 { NN a b c }\n",
            "T nn6 { NN @() }\n",
            "T nn7 { NN @('a', '') }\n",
            "function MA { param([Parameter(Mandatory)]$P) \"p=[$P]\" }\n",
            "T m1 { MA '' }\n",
            "T m2 { MA $null }\n",
            "T m3 { MA @() }\n",
            "function MB { param([Parameter(Mandatory)][object[]]$P) \"p=[$P]\" }\n",
            "T m4 { MB @() }\n",
            "T m5 { MB $null }\n",
            "T m6 { MB @(1, $null) }\n",
            "T m7 { MB @('') }\n",
            "function MC { param([Parameter(Mandatory)][AllowNull()]$P, [Parameter(Mandatory)][AllowEmptyCollection()][string[]]$Q) \"p=[$P] q=[$Q]\" }\n",
            "T m8 { MC $null @() }\n",
            "function MDX { param([Parameter(Mandatory)][int]$P) \"p=[$P]\" }\n",
            "T m9 { MDX $null }\n",
            "T m10 { MDX 0 }\n",
            "function ME { param([Parameter(Mandatory)][string[]]$P) \"p=[$P]\" }\n",
            "T m11 { ME $null }\n",
            "T m12 { ME '' }\n",
            "T m13 { ME @('a', $null) }\n",
            "function MF { param([Parameter(Mandatory)][hashtable]$P) \"p=[$($P.Count)]\" }\n",
            "T m14 { MF @{} }\n",
            "function MG { param([ValidateSet('a','b')]$X, [ValidateRange(1,5)]$Y, [ValidateLength(1,3)]$Z, [ValidatePattern('a')]$W) \"X=$X Y=$Y Z=$Z W=$W\" }\n",
            "T u1 { MG $null }\n",
            "T u2 { MG -Y $null }\n",
            "T u3 { MG -Z $null }\n",
            "T u4 { MG -W $null }\n",
            "T u5 { MG -Y 'abc' }\n",
            "T u6 { MG -Y 2, 9 }\n",
            "T u7 { MG -Z 12345 }\n",
            "T u8 { MG -Z ab, abcd }\n",
            "T u9 { MG -W b, a }\n",
            "T u10 { MG -X a, q }\n",
            "function MH { param([ValidateRange('NonNegative')]$A, [ValidateRange('Negative')]$B, [ValidateRange('NonPositive')]$C, [ValidateRange(0, [int]::MaxValue)][int]$D) \"ok $A $B $C $D\" }\n",
            "T w2 { MH -B 0 }\n",
            "T w3 { MH -C 1 }\n",
            "T w5 { MH -D -3 }\n",
            "function MIX { param([Parameter(ValueFromPipeline)][ValidateSet('a','b')]$X) process { \"X=$X\" } }\n",
            "T y1 { 'a', 'b' | MIX }\n",
            "T y2 { MIX c }\n",
        ),
        concat!(
            "s1 !! Cannot validate argument on parameter 'Environment'. The argument \"bogus\" does not belong to the set \"Development,test,prod\" specified by the ValidateSet attribute. Supply an argument that is in the set and then try the command again.\n",
            "s2 => E=TEST C=\n",
            "s3 => E=dflt C=\n",
            "s4 !! Cannot validate argument on parameter 'C'. The argument \"X\" does not belong to the set \"x,y\" specified by the ValidateSet attribute. Supply an argument that is in the set and then try the command again.\n",
            "s5 => E=dflt C=x\n",
            "s6 !! Cannot validate argument on parameter 'Environment'. The argument \"\" does not belong to the set \"Development,test,prod\" specified by the ValidateSet attribute. Supply an argument that is in the set and then try the command again.\n",
            "sa1 => L=a|b\n",
            "sa2 !! Cannot validate argument on parameter 'L'. The argument \"z\" does not belong to the set \"a,b\" specified by the ValidateSet attribute. Supply an argument that is in the set and then try the command again.\n",
            "sa3 => L=\n",
            "sa4 !! Cannot validate argument on parameter 'L'. The argument is null, empty, or an element of the argument collection contains a null value. Supply a collection that does not contain any null values and then try the command again.\n",
            "sn1 => N=1440\n",
            "sn2 !! Cannot validate argument on parameter 'N'. The argument \"7\" does not belong to the set \"2160,1440\" specified by the ValidateSet attribute. Supply an argument that is in the set and then try the command again.\n",
            "se1 !! Cannot validate argument on parameter 'N'. bad q of a,b\n",
            "r1 !! Cannot validate argument on parameter 'N'. The 0 argument is less than the minimum allowed range of 1. Supply an argument that is greater than or equal to 1 and then try the command again.\n",
            "r2 !! Cannot validate argument on parameter 'N'. The 101 argument is greater than the maximum allowed range of 100. Supply an argument that is less than or equal to 100 and then try the command again.\n",
            "r3 => N=100 P= D=0\n",
            "r4 !! Cannot validate argument on parameter 'P'. The argument \"0\" cannot be validated because its value is not greater than zero.\n",
            "r5 !! Cannot validate argument on parameter 'D'. The 3 argument is greater than the maximum allowed range of 2. Supply an argument that is less than or equal to 2 and then try the command again.\n",
            "r6 => N=500 P= D=0\n",
            "p1 => S=AB1 O=\n",
            "p2 !! Cannot validate argument on parameter 'S'. The argument \"abcd\" does not match the \"^[a-z]{2}[^\\]]$\" pattern. Supply an argument that matches \"^[a-z]{2}[^\\]]$\" and try the command again.\n",
            "p3 !! Cannot validate argument on parameter 'O'. The argument \"ab\" does not match the \"^A\" pattern. Supply an argument that matches \"^A\" and try the command again.\n",
            "sc1 => N=4 M= Q=\n",
            "sc2 !! Cannot validate argument on parameter 'N'. The \" $_ -gt 3 \" validation script for the argument with value \"2\" did not return a result of True. Determine why the validation script failed, and then try the command again.\n",
            "sc3 !! Cannot validate argument on parameter 'M'. not x\n",
            "sc4 !! Cannot validate argument on parameter 'Q'. need one, not 2\n",
            "ln1 !! Cannot validate argument on parameter 'S'. The character length (1) of the argument is too short. Specify an argument with a length that is greater than or equal to \"2\", and then try the command again.\n",
            "ln2 !! Cannot validate argument on parameter 'S'. The character length (5) of the argument is too long. Specify an argument with a length that is shorter than or equal to \"4\", and then try the command again.\n",
            "ln3 => S=abc C=\n",
            "ln4 !! Cannot validate argument on parameter 'C'. The parameter requires at least 1 value(s) and no more than 2 value(s) - 3 value(s) were provided.\n",
            "ln5 !! Cannot validate argument on parameter 'C'. The parameter requires at least 1 value(s) and no more than 2 value(s) - 0 value(s) were provided.\n",
            "nn1 !! Cannot validate argument on parameter 'S'. The argument is null or empty. Provide an argument that is not null or empty, and then try the command again.\n",
            "nn2 !! Cannot validate argument on parameter 'S'. The argument is null or empty. Provide an argument that is not null or empty, and then try the command again.\n",
            "nn3 !! Cannot validate argument on parameter 'N'. The argument is null. Provide a valid value for the argument, and then try running the command again.\n",
            "nn4 !! Cannot validate argument on parameter 'W'. The argument is null, empty, or consists of only white-space characters. Provide an argument that contains non white-space characters, and then try the command again.\n",
            "nn5 => S=a N=b W=c\n",
            "nn6 !! Cannot validate argument on parameter 'S'. The argument is null, empty, or an element of the argument collection contains a null value. Supply a collection that does not contain any null values and then try the command again.\n",
            "nn7 !! Cannot validate argument on parameter 'S'. The argument is null, empty, or an element of the argument collection contains a null value. Supply a collection that does not contain any null values and then try the command again.\n",
            "m1 => p=[]\n",
            "m2 !! Cannot bind argument to parameter 'P' because it is null.\n",
            "m3 => p=[]\n",
            "m4 !! Cannot bind argument to parameter 'P' because it is an empty array.\n",
            "m5 !! Cannot bind argument to parameter 'P' because it is null.\n",
            "m6 !! Cannot bind argument to parameter 'P' because it is null.\n",
            "m7 => p=[]\n",
            "m8 => p=[] q=[]\n",
            "m9 => p=[0]\n",
            "m10 => p=[0]\n",
            "m11 !! Cannot bind argument to parameter 'P' because it is null.\n",
            "m12 !! Cannot bind argument to parameter 'P' because it is an empty string.\n",
            "m13 !! Cannot bind argument to parameter 'P' because it is null.\n",
            "m14 => p=[0]\n",
            "u1 !! Cannot validate argument on parameter 'X'. The argument is null, empty, or an element of the argument collection contains a null value. Supply a collection that does not contain any null values and then try the command again.\n",
            "u2 !! Cannot validate argument on parameter 'Y'. The argument is null, empty, or an element of the argument collection contains a null value. Supply a collection that does not contain any null values and then try the command again.\n",
            "u3 !! Cannot validate argument on parameter 'Z'. The argument is null, empty, or an element of the argument collection contains a null value. Supply a collection that does not contain any null values and then try the command again.\n",
            "u4 !! Cannot validate argument on parameter 'W'. The argument is null, empty, or an element of the argument collection contains a null value. Supply a collection that does not contain any null values and then try the command again.\n",
            "u5 !! Cannot validate argument on parameter 'Y'. The argument cannot be validated because its type \"String\" is not the same type (Int32) as the maximum and minimum limits of the parameter. Make sure the argument is of type Int32 and then try the command again.\n",
            "u6 !! Cannot validate argument on parameter 'Y'. The 9 argument is greater than the maximum allowed range of 5. Supply an argument that is less than or equal to 5 and then try the command again.\n",
            "u7 !! Cannot validate argument on parameter 'Z'. The ValidateLength attribute cannot be applied to a parameter that is not a string or string[] parameter. Make the parameter a string or string[] parameter.\n",
            "u8 !! Cannot validate argument on parameter 'Z'. The character length (4) of the argument is too long. Specify an argument with a length that is shorter than or equal to \"3\", and then try the command again.\n",
            "u9 !! Cannot validate argument on parameter 'W'. The argument \"b\" does not match the \"a\" pattern. Supply an argument that matches \"a\" and try the command again.\n",
            "u10 !! Cannot validate argument on parameter 'X'. The argument \"q\" does not belong to the set \"a,b\" specified by the ValidateSet attribute. Supply an argument that is in the set and then try the command again.\n",
            "w2 !! Cannot validate argument on parameter 'B'. The argument \"0\" cannot be validated because its value is not less than zero.\n",
            "w3 !! Cannot validate argument on parameter 'C'. The argument \"1\" cannot be validated because its value is not less than or equal to zero.\n",
            "w5 !! Cannot validate argument on parameter 'D'. The -3 argument is less than the minimum allowed range of 0. Supply an argument that is greater than or equal to 0 and then try the command again.\n",
            "y1 => X=a X=b\n",
            "y2 !! Cannot validate argument on parameter 'X'. The argument \"c\" does not belong to the set \"a,b\" specified by the ValidateSet attribute. Supply an argument that is in the set and then try the command again.\n",
        ),
    );
}

#[test]
fn a_scripts_checks_stop_it_and_its_names_are_found() {
    let dir = temp_dir("translated");
    std::fs::write(
        dir.join("s.ps1"),
        "[CmdletBinding()]\nparam([Parameter(Position = 0, ValueFromRemainingArguments = $true)][string[]]$Targets, [Alias('Env', 'E')][ValidateSet('Development', 'test', 'prod')][string]$Environment = 'test')\n\"$($Targets -join '|') $Environment\"\n",
    )
    .unwrap();
    let (out, err, code) = crate::testing::run(&dir, "./s.ps1 index admin; ./s.ps1 index -Env prod admin; ./s.ps1 -E test; ./s.ps1 x -Environ PROD");
    assert_eq!((out.as_str(), err.as_str(), code), ("index|admin test\nindex|admin prod\n test\nx PROD\n", "", 0));
    let (out, err, code) = crate::testing::run(&dir, "./s.ps1 -Environment bogus");
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(err.contains("Cannot validate argument on parameter 'Environment'. The argument \"bogus\" does not belong to the set \"Development,test,prod\""), "{err}");
}

/// 2026-12-15: `kill -TERM` in a script was Proxy Terminal's own kill, which failed at the signal and left the process
/// running: on Linux and macOS it's the computer's program, as PowerShell has no alias of that name there.
#[test]
fn kill_is_the_computers_program_but_on_windows() {
    assert_eq!(t("kill -TERM -- \"-$id\" 2>&1 | Out-Null"), "^kill -TERM -- \"-$id\" 2>&1 | ignore\n");
    assert_eq!(t("Stop-Process -Id 5"), "kill 5\n");
}

/// On Windows PowerShell's `kill` is Stop-Process, so the shell runs its own there.
#[test]
fn kill_on_windows_is_stop_process() {
    let (out, err) = super::tests::run_on("windows", "kill -Id 98 -Force\n'on'");
    assert!(out.contains("on") && err.contains("98"), "{out}{err}");
}
