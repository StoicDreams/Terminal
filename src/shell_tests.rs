//! The shell's tests: its language run on a played computer, in temporary folders.

use crate::testing::{programs, run, shell_in, temp_dir};

fn out(script: &str) -> String {
    let (out, err, _) = run(&temp_dir("shell"), script);
    assert_eq!(err, "", "{script}");
    out
}

#[test]
fn variables_text_and_values() {
    assert_eq!(out("let name = \"world\"; echo \"Hello, $name!\"; echo 'not $name'"), "Hello, world!\nnot $name\n");
    assert_eq!(out("let n = 2; let n += 3; $n * 2; let s = \"a\"; let s += \"b\"; $s"), "10\nab\n");
    assert_eq!(out("let list = [1, 2]; let list += 3; $list[-1]; $list.count; let m = {a: {b: 1}}; let m.a.b = 5; $m.a.b; let m[\"new\"] = 1; $m.new"), "3\n3\n5\n1\n");
    assert_eq!(out("echo \"${missing}x\"; $nothing == null"), "x\ntrue\n");
    assert_eq!(out("let f = \"file\"; echo \"$f.txt ${f}s $(echo sub)\""), "file.txt files sub\n");
}

#[test]
fn the_environment_is_read_set_and_passed_to_programs() {
    let dir = temp_dir("shell");
    let (shell, _, _) = shell_in(&dir, programs());
    drop(shell);
    let (out, _, _) = run(&dir, "export GREETING=hi; $GREETING; $env.GREETING; export N = 3; env | where { $it =~ '^(N|GREETING)=' } | join ,; unset GREETING; $GREETING == null");
    assert_eq!(out, "hi\nhi\nGREETING=hi,N=3\ntrue\n");
}

#[test]
fn expressions_compare_and_compute() {
    assert_eq!(out("1 + 2 * 3; 7 / 2; 6 / 3; 7 % 3; -2 + 1; \"10\" == 10; \"a\" == \"A\"; 2 < 10; \"b\" > \"a\""), "7\n3.5\n2\n1\n-1\ntrue\nfalse\ntrue\ntrue\n");
    assert_eq!(out("2 in [1, 2]; \"x\" not-in [\"y\"]; \"ell\" in \"hello\"; 1..3; !true; [1] + [2] | count"), "true\ntrue\ntrue\n1\n2\n3\nfalse\n2\n");
    assert_eq!(out("if \"v1.25\" =~ 'v(\\d+)\\.(?<minor>\\d+)' { $matches[1]; $matches.minor }"), "1\n25\n");
}

#[test]
fn operators_ending_in_i_compare_text_ignoring_case() {
    assert_eq!(out("\"MyFiCDN\" eqi \"myficdn\"; \"a\" nei \"A\"; \"b\" gti \"A\"; \"B\" lti \"a\"; \"a\" lei \"A\"; \"a\" gei \"B\"; 10 eqi \"10\""), "true\nfalse\ntrue\nfalse\ntrue\nfalse\ntrue\n");
    assert_eq!(out("\"X\" ini [\"x\", \"y\"]; \"X\" in [\"x\"]; \"Z\" not-ini [\"x\"]; \"NAME\" ini {name: 1}"), "true\nfalse\ntrue\ntrue\n");
    // (Keys in a map, found in place: any case of either side, letters beyond ASCII too, and not-ini its opposite)
    assert_eq!(
        out("let m = {Alpha: 1, ÉCOLE: 2}; \"alpha\" ini $m; \"ALPHA\" ini $m; \"école\" ini $m; \"beta\" ini $m; \"Alpha\" not-ini $m; \"beta\" not-ini $m"),
        "true\ntrue\ntrue\nfalse\nfalse\ntrue\n"
    );
    assert_eq!(out("switch -i \"B\" { case \"b\" { echo matched } default { echo none } }; switch \"B\" { case \"b\" { echo matched } default { echo none } }"), "matched\nnone\n");
}

#[test]
fn if_else_loops_and_switch() {
    assert_eq!(out("let n = 3; if $n > 5 { echo big } else if $n > 2 { echo middle } else { echo small }"), "middle\n");
    assert_eq!(out("let i = 0; while $i < 3 { let i += 1; if $i == 2 { continue }; echo $i }"), "1\n3\n");
    assert_eq!(out("for x in [1, 2, 3] { if $x == 3 { break }; echo $x }; for x in (null) { echo never }"), "1\n2\n");
    assert_eq!(out("let n = 0; loop { let n += 1; if $n == 4 { break } }; $n"), "4\n");
    assert_eq!(out("for k in [\"b\", \"z\"] { switch $k { case \"a\", \"b\" { echo ab } default { echo other } } }"), "ab\nother\n");
    assert_eq!(out("let v = (if true { \"yes\" } else { \"no\" }); $v"), "yes\n");
}

#[test]
fn functions_take_parameters_by_place_or_name_and_output_what_they_run() {
    let script = "fn greet(who, greeting = \"Hello\", --loud) {\n  let text = \"$greeting, $who\"\n  if $loud { upper $text } else { $text }\n}\ngreet Ann; greet -Greeting Hi Bo; greet --loud Cy; let kept = (greet Di); \"[$kept]\"";
    assert_eq!(out(script), "Hello, Ann\nHi, Bo\nHELLO, CY\n[Hello, Di]\n");
    assert_eq!(out("fn two() { echo a; return \"b\"; echo never }; two | count; fn rest(first) { $args | join , }; rest 1 2 3"), "2\n2,3\n");
    assert_eq!(out("let outer = 1; fn change() { let outer = 2; $outer }; change; $outer"), "2\n1\n");
    let (_, err, code) = run(&temp_dir("shell"), "fn deep() { deep }; deep");
    assert!(err.contains("more than 200 deep") && code == 1, "{err}");
}

#[test]
fn try_catch_finally_and_throw() {
    assert_eq!(out("try { throw \"broke\" } catch e { echo \"caught $e\" } finally { echo done }"), "caught broke\ndone\n");
    assert_eq!(out("set stop-on-error; try { rm missing } catch { echo \"caught: $error\" }"), "caught: rm: missing: no such file or folder\n");
    let (out, err, code) = run(&temp_dir("shell"), "try { throw \"up\" } finally { echo cleaned }; echo never");
    assert_eq!((out.as_str(), code), ("cleaned\n", 1));
    assert!(err.contains("Error: up"), "{err}");
}

#[test]
fn a_chain_outputs_a_value_only_when_it_ran_last() {
    assert_eq!(out("let n = 3; $n > 2 && echo big; $n > 5 && echo never; ($n > 2 && $n < 5); (false || \"fallback\"); (1 && 0)"), "big\nfalse\ntrue\nfallback\n0\n");
}

#[test]
fn exit_codes_and_chains() {
    assert_eq!(out("fail 3 2> /dev/null; $?; $exitcode; echo next; $?; $exitcode; true && echo yes; false && echo no; false || echo fallback"), "3\n3\nnext\n0\n3\nyes\nfallback\n");
    assert_eq!(out("! false && echo negated; let ok = (exists nothing) || \"default\"; $ok"), "negated\ndefault\n");
    let (_, err, code) = run(&temp_dir("shell"), "exit 4");
    assert_eq!((err.as_str(), code), ("", 4));
    let (_, err, code) = run(&temp_dir("shell"), "nosuchtool --flag");
    assert!(err.contains("nosuchtool: command not found") && code == 127, "{err}");
}

#[test]
fn programs_get_arguments_and_pipes_carry_text_and_values() {
    assert_eq!(out("git status --short"), "git status --short\n");
    assert_eq!(out("let files = [\"a b\", \"c\"]; git add $files"), "git add a b c\n");
    assert_eq!(out("echo hello | upper; git log | upper | lower; let lines = (git one); $lines"), "HELLO\ngit log\ngit one\n");
    assert_eq!(out("[\"x\", \"y\"] | upper | count; (git a) | starts-with git"), "2\ntrue\n");
}

#[test]
fn redirection_writes_reads_and_hides() {
    let dir = temp_dir("shell");
    let (out, err, _) = run(&dir, "git one > log.txt; git two >> log.txt; echo three >> log.txt; both 2> err.txt; both 2>&1 | count; both 2> /dev/null > /dev/null; upper < log.txt; rm missing 2> /dev/null || echo quiet");
    assert_eq!(std::fs::read_to_string(dir.join("log.txt")).unwrap(), "git one\ngit two\nthree\n");
    assert_eq!(std::fs::read_to_string(dir.join("err.txt")).unwrap(), "to-err\n");
    assert_eq!(out, "to-out\n2\nGIT ONE\nGIT TWO\nTHREE\nquiet\n");
    assert_eq!(err, "");
}

#[test]
fn bare_patterns_become_the_files_they_match() {
    let dir = temp_dir("shell");
    for name in ["b.rs", "a.rs", "c.txt"] {
        std::fs::write(dir.join(name), "").unwrap();
    }
    let (out, _, _) = run(&dir, "git add *.rs; git add '*.rs' \"*.md\" *.md; echo ~/x");
    assert_eq!(out, format!("git add a.rs b.rs\ngit add *.rs *.md *.md\n{}/x\n", dir.display()));
}

#[test]
fn scripts_run_with_their_arguments_parameters_and_exit_code() {
    let dir = temp_dir("shell");
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::write(dir.join("tools/build.proxsh"), "params(target = \"debug\", --clean)\nif $clean { echo cleaning }\necho \"building $target in $(basename $scriptdir)\"\n$args | join ,\nexit 3\n").unwrap();
    let (out, _, code) = run(&dir, "./tools/build.proxsh release --clean extra more; $?; $exitcode");
    assert_eq!(out, "cleaning\nbuilding release in tools\nextra,more\n3\n3\n");
    assert_eq!(code, 0);
    let (mut shell, out, _) = shell_in(&dir, programs());
    let code = shell.run_file(&dir.join("tools/build.proxsh"), vec!["-Target".into(), "x".into()]);
    assert_eq!((out.text().as_str(), code), ("building x in tools\n\n", 3));
}

#[test]
fn errexit_stops_at_a_failing_program_but_not_in_conditions() {
    let (out, err, code) = run(&temp_dir("shell"), "set -e; if fail 1 { } ; fail 1 || echo handled; fail 5; echo never");
    assert_eq!((out.as_str(), code), ("handled\n", 1));
    assert!(err.contains("a command failed with exit code 5"), "{err}");
}

#[test]
fn errors_say_their_line() {
    let (_, err, code) = run(&temp_dir("shell"), "echo ok\n\nthrow \"third line\"");
    assert_eq!((err.as_str(), code), ("Error: third line (line 3)\n", 1));
    let (_, err, code) = run(&temp_dir("shell"), "echo (");
    assert!(err.starts_with("proxsh: line 1, column 7") && code == 2, "{err}");
}

#[test]
fn adding_to_a_variable_changes_it_where_it_is_and_keeps_it_when_it_fails() {
    // (A long list added to item by item, as scripts build one: in place, not copied each time)
    let (out, _, _) = run(&temp_dir("shell"), "let parts = []\nfor i in 1..20000 { let parts += [\"item-$i\"] }\n$parts.count\nlet m = {k: [1]}\nlet m.k += [2]\n$m.k | join ,");
    assert_eq!(out, "20000\n1,2\n");
    let (out, err, _) = run(&temp_dir("shell"), "let n = [1, 2]\nfn outer() { let n += [3]; $n.count }\nouter\n$n.count\nlet s = [1]\ntry { let s += {k: 1}; let s = 5 + \"x\" } catch e { eprint $e }\nlet t = 4\ntry { let t += \"x\" } catch e { eprint $e }\n$s.count\n$t");
    assert_eq!(out, "3\n2\n2\n4\n");
    assert!(err.contains("can't add"), "{err}");
}

#[test]
fn a_script_named_by_a_relative_path_knows_its_folder() {
    // (Before, `proxsh Setup.ps1` gave an empty $scriptdir, so $PSScriptRoot was empty)
    let dir = temp_dir("shell");
    std::fs::create_dir_all(dir.join("tools")).unwrap();
    std::fs::write(dir.join("tools/where.proxsh"), "basename $scriptdir").unwrap();
    let (mut shell, out, _) = shell_in(&dir, programs());
    shell.run_file(std::path::Path::new("tools/where.proxsh"), vec![]);
    assert_eq!(out.text(), "tools\n");
}

/// An `if` or `switch` that ran no branch, and a `while` its condition ended, succeed as a shell's do: the false
/// condition left `$?` failed, so a script ending in `if $exitcode { exit $exitcode }` (Task Proxy's commit script)
/// exited 1 after everything passed, 2026-12-10.
#[test]
fn an_if_switch_or_while_that_ran_nothing_succeeds() {
    for script in ["if false { echo x }", "fail 3 2> /dev/null; if false { }", "switch 1 { case 2 { } }", "while false { }", "let i = 0; while $i < 2 { let i += 1 }", "let exitcode = 0; if $exitcode { exit $exitcode }"] {
        let (_, _, code) = run(&temp_dir("shell"), script);
        assert_eq!(code, 0, "{script}");
    }
    // (A loop's status is its body's last, not the condition's that ended it)
    let (_, _, code) = run(&temp_dir("shell"), "let i = 0; while $i < 1 { let i += 1; fail 2 2> /dev/null }");
    assert_eq!(code, 2);
    assert_eq!(out("if false { }; $?; while false { }; $?"), "0\n0\n");
}

/// A script marked as translated from PowerShell (`translate::POWERSHELL_MARK`, first or after a `#!` line) runs with
/// PowerShell's behaviors, as its `.ps1` did, however it is run: on its own, called, or sourced; an unmarked one, or one
/// with the mark further down, runs as Proxy Terminal's language (2026-12-11: a converted script printed true, not
/// True, and exited with its last program's code, not 0).
#[test]
fn a_script_marked_as_translated_runs_with_powershells_behaviors() {
    let dir = temp_dir("shell");
    let body = "1 == 1\nlet m = {Name: 1}\n\"name\" ini $m\nfail 3\n";
    std::fs::write(dir.join("marked.proxsh"), format!("# proxsh: powershell\n{body}")).unwrap();
    std::fs::write(dir.join("shebang.proxsh"), format!("#!/usr/bin/env proxsh\n# Proxsh: PowerShell\n{body}")).unwrap();
    std::fs::write(dir.join("plain.proxsh"), body).unwrap();
    std::fs::write(dir.join("later.proxsh"), format!("# a note\n# proxsh: powershell\n{body}")).unwrap();
    for (name, text, code) in [("marked", "True\nTrue\n", 0), ("shebang", "True\nTrue\n", 0), ("plain", "true\ntrue\n", 3), ("later", "true\ntrue\n", 3)] {
        let (mut shell, out, _) = shell_in(&dir, programs());
        assert_eq!(shell.run_file(&dir.join(format!("{name}.proxsh")), Vec::new()), code, "{name}");
        assert_eq!(out.text(), text, "{name}");
    }
    let (out, _, _) = run(&dir, "./marked.proxsh; source ./marked.proxsh; 1 == 1");
    assert_eq!(out, "True\nTrue\nTrue\nTrue\ntrue\n");
}

/// A PowerShell script run on its own exits 0 when it ends without `exit`, as `pwsh -File` does, whatever its last
/// program did; a Proxy Terminal script exits with its last command's status.
#[test]
fn a_powershell_script_that_ends_without_exit_exits_0() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("last.ps1"), "Write-Host start\nfail 3\n").unwrap();
    std::fs::write(dir.join("exits.ps1"), "exit 5\n").unwrap();
    std::fs::write(dir.join("last.proxsh"), "fail 3\n").unwrap();
    for (name, expected) in [("last.ps1", 0), ("exits.ps1", 5), ("last.proxsh", 3)] {
        let (mut shell, _, _) = shell_in(&dir, programs());
        assert_eq!(shell.run_file(&dir.join(name), Vec::new()), expected, "{name}");
    }
}

/// `2>&1` or `2> /dev/null` on a block, function or script sends the errors of everything run in it there, in order
/// with its output (a program's errors in `run { ... } 2>&1` went to the terminal, ahead of the output they came
/// after, 2026-12-10); what's assigned to a variable inside holds only its output.
#[test]
fn a_redirect_of_errors_covers_what_runs_inside() {
    let (out, err, _) = run(&temp_dir("shell"), "run { both } 2>&1 | each { \"X $it\" }; fn quiet() { both }; quiet 2> /dev/null");
    assert_eq!((out.as_str(), err.as_str()), ("X to-out\nX to-err\nto-out\n", ""));
    let (out, err, _) = run(&temp_dir("shell"), "fn get() { let v = (both); \"[$v]\" }; get 2>&1 | each { \"L $it\" }; both");
    assert_eq!((out.as_str(), err.as_str()), ("L [to-out]\nto-out\n", "to-err\nto-err\n"));
}

/// `set -e` ($PSNativeCommandUseErrorActionPreference) stops a PowerShell script for a program that failed, not for
/// a command that did (`-ErrorAction SilentlyContinue`'s failure stopped a Publish run by Task Proxy's commit script,
/// 2026-12-10); in Proxy Terminal's own scripts it stops for both.
#[test]
fn set_e_stops_a_powershell_script_only_for_programs() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("quiet.ps1"), "Get-Item ./missing -ErrorAction SilentlyContinue\nWrite-Host inner\n").unwrap();
    std::fs::write(dir.join("program.ps1"), "fail 4\nWrite-Host never\n").unwrap();
    let (out, err, code) = run(&dir, "set -e; ./quiet.ps1; echo done");
    assert_eq!((out.as_str(), err.as_str(), code), ("inner\ndone\n", "", 0));
    let (out, err, code) = run(&dir, "set -e; ./program.ps1; echo never");
    assert_eq!((out.as_str(), code), ("", 1));
    assert!(err.contains("a command failed with exit code 4"), "{err}");
    let (out, _, code) = run(&dir, "set -e; stat ./missing 2> /dev/null; echo never");
    assert_eq!((out.as_str(), code), ("", 1));
}

/// A PowerShell script's `\` divides folders on every system, as PowerShell reads `.\` and `sub\file` on Linux and
/// macOS too (2026-12-10: `Get-ChildItem -Path .\` looked for a file named `.\`); in Proxy Terminal's own scripts it
/// stays part of the name there.
#[test]
fn a_powershell_scripts_backslashes_divide_folders() {
    let dir = temp_dir("shell");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub/a.txt"), "one\n").unwrap();
    std::fs::write(dir.join("b.txt"), "").unwrap();
    std::fs::write(dir.join("script.ps1"), "Get-ChildItem -Path .\\ -Filter *.txt -Recurse -File | ForEach-Object { $_.Name } | Sort-Object\nTest-Path .\\sub\\a.txt\nGet-Content sub\\a.txt\n").unwrap();
    let (out, err, _) = run(&dir, "./script.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("a.txt\nb.txt\nTrue\none\n", ""));
    if !cfg!(windows) {
        let (out, _, _) = run(&dir, "exists 'sub\\a.txt'");
        assert_eq!(out, "false\n");
    }
}

/// Get-ChildItem -Recurse reads a path that isn't there as a name to find in its folder and below, finding nothing
/// without an error when none is, as pwsh does; without -Recurse, or with no folder above it, it's an error
/// (2026-12-10: a Publish's `-Path .\Docs -Recurse` with no Docs folder failed).
#[test]
fn a_recursive_listing_of_a_path_not_there_finds_that_name_below_its_folder() {
    let dir = temp_dir("shell");
    std::fs::create_dir_all(dir.join("deep/x")).unwrap();
    std::fs::write(dir.join("deep/x/nope"), "").unwrap();
    std::fs::write(dir.join("script.ps1"), "Get-ChildItem -Path ./nope -Recurse | ForEach-Object { $_.Name }\n\"r1 $?\"\nGet-ChildItem -Path ./Docs -Filter README.md -Recurse -File\n\"r2 $?\"\nGet-ChildItem -Path ./Docs 2>$null\n\"r3 $?\"\nGet-ChildItem -Path ./none/x.txt -Recurse 2>$null\n\"r4 $?\"\n").unwrap();
    let (out, err, _) = run(&dir, "./script.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("nope\nr1 True\nr2 True\nr3 False\nr4 False\n", ""));
}

/// In a PowerShell script $? is False after a pipeline any of whose commands failed, not only its last, as pwsh has it
/// (2026-12-10: `Get-ChildItem ./nope 2>$null | ForEach-Object { $_ }` left it True); a Proxy Terminal pipeline's
/// status stays its last command's.
#[test]
fn a_powershell_pipeline_fails_when_any_of_its_commands_did() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("script.ps1"), "Get-ChildItem ./nope 2>$null | ForEach-Object { $_ }\n\"c $?\"\nGet-ChildItem ./nope 2>&1 | ForEach-Object { 'x' } | Out-Null\n\"d $?\"\n'a' | ForEach-Object { $_ } | Out-Null\n\"e $?\"\n").unwrap();
    let (out, err, _) = run(&dir, "./script.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("c False\nd False\ne True\n", ""));
    let (out, _, _) = run(&dir, "ls ./nope 2> /dev/null | each { $it }; $?");
    assert_eq!(out, "0\n");
}

/// `script name = …` sets the running script's own variable (PowerShell's `$script:`), so a script another calls keeps
/// what its blocks and functions set in it, and its caller's variable of that name is left alone (2026-12-10: it set
/// the outermost script's, and a Publish's IncrementVersion found no version); `script` alone or as a command is still
/// the program of that name.
#[test]
fn a_script_scope_assignment_sets_the_running_scripts_own_variable() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("inner.ps1"), "$version = $null\n1,2 | ForEach-Object { $script:version = \"v$_\" }\nWrite-Host \"inner $version\"\nfunction F { $script:count = 5 }\nF\nWrite-Host \"count $count\"\n").unwrap();
    std::fs::write(dir.join("outer.ps1"), "$version = 'outer'\n& (Join-Path $PSScriptRoot 'inner.ps1')\nWrite-Host \"outer $version\"\n").unwrap();
    let (out, err, _) = run(&dir, "./outer.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("inner v2\ncount 5\nouter outer\n", ""));
    // (In Proxy Terminal's own script: the statement, and a variable and a command named script)
    let (out, _, _) = run(&dir, "let script = 3; script x = 4; $script + $x; script --version 2> /dev/null; $? != 0");
    assert_eq!(out, "7\ntrue\n");
}

/// What a command put out before `set -e` stopped it still goes down the rest of its pipeline, as PowerShell's goes
/// as it's written (2026-12-10: a Publish's failed test run left none of its output in the log).
#[test]
fn a_stopped_commands_output_still_goes_down_its_pipeline() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("check.ps1"), "$PSNativeCommandUseErrorActionPreference = $true\n& { both; fail 3 } | ForEach-Object { \"seen $_\" } | Out-Host\n").unwrap();
    let (out, err, code) = run(&dir, "./check.ps1");
    assert_eq!((out.as_str(), code), ("seen to-out\n", 1));
    assert!(err.contains("a command failed with exit code 3"), "{err}");
}

/// An error in a PowerShell script names the line written in it, not the line of its translation, and an error a
/// trap throws again names the line it was raised on (2026-12-10: a Publish's failure named a line past its end).
#[test]
fn an_error_in_a_powershell_script_names_the_line_written() {
    let dir = temp_dir("shell");
    let script = "$ErrorActionPreference = 'Stop'\ntrap {\n    Write-Host trapped\n    break\n}\nfunction Invoke-Check([string]$Name) {\n    $global:LASTEXITCODE = 0\n    fail 5 2>&1 | Out-Null\n    if ($LASTEXITCODE) { throw \"$Name failed\" }\n}\n\nInvoke-Check 'Run'\n";
    std::fs::write(dir.join("check.ps1"), script).unwrap();
    let (out, err, _) = run(&dir, "./check.ps1");
    assert_eq!(out, "trapped\n");
    assert!(err.contains("Run failed (") && err.trim_end().ends_with("check.ps1, line 9)"), "{err}");
    std::fs::write(dir.join("native.ps1"), format!("$PSNativeCommandUseErrorActionPreference = $true\n{script}")).unwrap();
    let (_, err, _) = run(&dir, "./native.ps1");
    assert!(err.trim_end().ends_with("native.ps1, line 9)"), "{err}");
}

/// An object's FullName, BaseName and the like (which the translation reads and sets as a file's `.path`, `.stem` ...)
/// are its own when it has them, read and set, a hashtable's too (2026-12-10: a Pester
/// configuration's Filter.FullName was set as a new `path`, so the filter was lost).
#[test]
fn an_objects_fullname_is_read_and_set_where_the_translation_names_a_files() {
    let dir = temp_dir("shell");
    let script = "$o = [pscustomobject]@{ FullName = 'a'; BaseName = 'b' }\n$o.FullName = 'c'\n\"$($o.FullName) $($o.BaseName)\"\n$o | ConvertTo-Json -Compress\n$h = @{ FullName = 'x' }\n$h.FullName\n";
    std::fs::write(dir.join("names.ps1"), script).unwrap();
    let (out, err, _) = run(&dir, "./names.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("c b\n{\"FullName\":\"c\",\"BaseName\":\"b\"}\nx\n", ""), "{out}");
}

/// A .NET collection a function (or block) changes with Add, Clear and the like is the one its caller holds, as
/// PowerShell's objects are, not a new one of the function's (2026-12-10: a list a Pester test file's BeforeAll made,
/// which its function added each temporary folder to, was still empty for AfterAll to clean up).
#[test]
fn a_collection_a_function_changes_is_its_callers() {
    let dir = temp_dir("shell");
    let script = "$log = [System.Collections.Generic.List[string]]::new()\n$log.Add('a')\nfunction Add-One { $log.Add('b') }\nAdd-One\n& { $log.Add('c') }\n$sb = [System.Text.StringBuilder]::new()\nfunction Write-It { [void]$sb.Append('x') }\nWrite-It\n\"$($log -join ',') $sb\"\nfunction Clear-It { $log.Clear() }\nClear-It\n$log.Count\n";
    std::fs::write(dir.join("adds.ps1"), script).unwrap();
    let (out, err, _) = run(&dir, "./adds.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("a,b,c x\n0\n", ""));
}

/// `$true`, `$false` and `$null` piped on are values (one $null, as PowerShell pipes it), not the commands of those
/// names (2026-12-10: `$true | Should -Be $false` piped nothing).
#[test]
fn true_false_and_null_piped_on_are_values() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("piped.ps1"), "$true | ForEach-Object { \"got $_\" }\n$false | ForEach-Object { \"got $_\" }\n$null | ForEach-Object { 'one null' }\n").unwrap();
    let (out, err, _) = run(&dir, "./piped.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("got True\ngot False\none null\n", ""));
}

/// In a translated script's try, a missing command stops it, as PowerShell's statement-stopping errors do, and its
/// catch's `$_` is the error even in a switch's case (2026-12-10: a missing command in a try went on to the next
/// statement, and a catch in a switch's case read the value switched on).
#[test]
fn a_missing_command_in_a_try_is_caught_as_its_error() {
    let dir = temp_dir("shell");
    let script = "try { Get-NothingAtAll; 'went on' } catch { \"caught: $($_.Exception.Message.Split([char]10)[0])\" }\nswitch ('a') { 'a' { try { throw 'boom' } catch { \"in case: $_\" } } }\nGet-NothingAtAll 2> $null\n'after'\n";
    std::fs::write(dir.join("missing.ps1"), script).unwrap();
    let (out, _, _) = run(&dir, "./missing.ps1");
    assert_eq!(out, "caught: The term 'Get-NothingAtAll' is not recognized as a name of a cmdlet, function, script file, or executable program.\nin case: boom\nafter\n");
}

/// A list a PowerShell function, script block or script puts out goes on as its items, as PowerShell's output does,
/// and `return ,$x` keeps it whole (2026-12-10: `@(Get-CodeChanges)` held every changed file as one, so a Publish
/// incremented the wrong crate's version); Proxy Terminal's own functions put out a list as one value.
#[test]
fn a_list_a_powershell_function_puts_out_goes_on_as_its_items() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("list.ps1"), "return @('x', 'y')\n").unwrap();
    let script = "$files = @('a', 'b')\nfunction Get-Files { return @($files | Where-Object { $_ }) }\nfunction Get-Whole { return ,$files }\nGet-Files | ForEach-Object { \"item $_\" }\n$all = @(Get-Files)\n$whole = @(Get-Whole)\n$block = @(& { $files })\n$script = @(& (Join-Path $PSScriptRoot 'list.ps1'))\n\"$($all.Count) $($whole.Count) $($block.Count) $($script.Count)\"\n";
    std::fs::write(dir.join("check.ps1"), script).unwrap();
    let (out, err, _) = run(&dir, "./check.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("item a\nitem b\n2 1 2 2\n", ""));
    let (out, _, _) = run(&dir, "fn pair() { [1, 2] }; pair | each { \"n $it\" }");
    assert_eq!(out, "n 1 2\n");
}

/// A PowerShell script the translator refuses (one using Pester's -CI, which the runner hasn't) is run with PowerShell
/// when a translated script calls it and PowerShell is installed, its arguments passed on and its exit code its
/// $LASTEXITCODE, which doesn't stop the caller for `set -e` (2026-12-10: a Publish run by Proxy Terminal failed
/// calling its Pester tests' script). What isn't translated is said, once, and without PowerShell, that it isn't there.
#[test]
fn a_script_it_cant_translate_is_run_with_powershell_when_its_installed() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("pester.ps1"), "param([string]$Name, [switch]$Fast)\nInvoke-Pester -CI\n").unwrap();
    let caller = "$PSNativeCommandUseErrorActionPreference = $true\n$a = @{ Name = 'x y'; Fast = $true }\n& (Join-Path $PSScriptRoot 'pester.ps1') @a\n& $PSScriptRoot/pester.ps1 -Name \"it's\", 2 -Fast:$false\n\"code $LASTEXITCODE\"\n";
    std::fs::write(dir.join("caller.ps1"), caller).unwrap();
    let system = programs().with("pwsh", |spawn, _, out, _| {
        let _ = writeln!(out, "pwsh {}", spawn.args.join("|"));
        4
    });
    let (mut shell, out, err) = shell_in(&dir, system);
    let code = shell.run_file(&dir.join("caller.ps1"), Vec::new());
    let script = crate::value::path_text(&dir.join("pester.ps1"));
    assert_eq!(out.text(), format!("pwsh -NoProfile|-File|{script}|-Name|x y|-Fast:$true\npwsh -NoProfile|-Command|& '{script}' -Name @('it''s', (2)) -Fast:$false; exit $LASTEXITCODE\ncode 4\n"));
    assert_eq!(err.text(), format!("proxsh: {script} can't be fully converted from PowerShell:\n  line 2: Invoke-Pester's -CI isn't translated\nproxsh: running it with pwsh instead.\n"));
    assert_eq!(code, 0);
    let (_, err, _) = run(&dir, "./caller.ps1");
    assert!(err.contains("proxsh: pwsh isn't available to run it instead") && err.contains("Invoke-Pester"), "{err}");
}

/// 2026-12-15: a script proxsh was started for ran as far as it could be translated though PowerShell was there. One
/// that can't all be, or whose dot-sourced script can't, is PowerShell's to run from the start, as a -Command is; what
/// can't is said first, and without PowerShell, that it isn't there, then it runs as far as it can.
#[test]
fn a_script_started_that_cant_all_be_translated_is_powershells_to_run() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("bad.ps1"), "'before'\n$ExecutionContext.Host\n").unwrap();
    std::fs::write(dir.join("lib.ps1"), "function Lib {\n  $ExecutionContext.Host\n}\n").unwrap();
    std::fs::write(dir.join("a.ps1"), ". \"$PSScriptRoot/lib.ps1\"\n'a'\n").unwrap();
    std::fs::write(dir.join("b.ps1"), ". (Join-Path $PSScriptRoot 'lib.ps1')\n'b'\n").unwrap();
    std::fs::write(dir.join("fine.ps1"), "'fine'\n").unwrap();
    let pwsh = || {
        programs().with("pwsh", |spawn, _, out, _| {
            let _ = writeln!(out, "pwsh {}", spawn.args.join("|"));
            5
        })
    };
    let at = |name: &str| crate::value::path_text(&dir.join(name));
    for (name, problem) in [("bad.ps1", "line 2".to_string()), ("a.ps1", format!("{}, line 2", at("lib.ps1"))), ("b.ps1", format!("{}, line 2", at("lib.ps1")))] {
        let (mut shell, out, err) = shell_in(&dir, pwsh());
        let code = shell.run_file(&dir.join(name), vec!["-Name".into(), "x y".into()]);
        assert_eq!((out.text(), code), (format!("pwsh -NoProfile|-File|{}|-Name|x y\n", at(name)), 5));
        let said = format!("proxsh: {} can't be fully converted from PowerShell:\n  {problem}: $ExecutionContext isn't translated\n", at(name));
        assert_eq!(err.text(), format!("{said}proxsh: running it with pwsh instead.\n"));
        let (mut shell, out, err) = shell_in(&dir, programs());
        let code = shell.run_file(&dir.join(name), Vec::new());
        assert!(err.text().starts_with(&format!("{said}proxsh: pwsh isn't available to run it instead, so it runs only as far as it can be converted.\n")), "{}", err.text());
        assert_eq!((out.text().as_str(), code), match name {
            "bad.ps1" => ("before\n", 1),
            "a.ps1" => ("a\n", 0),
            _ => ("b\n", 0),
        });
    }
    let (mut shell, out, err) = shell_in(&dir, pwsh());
    assert_eq!((shell.run_file(&dir.join("fine.ps1"), Vec::new()), out.text().as_str(), err.text().as_str()), (0, "fine\n", ""));
    let (mut shell, out, err) = shell_in(&dir, pwsh());
    assert_eq!(shell.run_powershell("$ExecutionContext.Host", vec!["x".into()]), 5);
    assert_eq!(out.text(), "pwsh -NoProfile|-Command|$ExecutionContext.Host|x\n");
    assert!(err.text().contains("the command can't be fully converted"), "{}", err.text());
}

/// Task Proxy's own program is Proxy Terminal only with --proxy-terminal first, which a script starting another with
/// the PowerShell that runs it (`(Get-Process -Id $PID).Path`) doesn't know.
#[test]
fn a_program_with_proxy_terminal_in_it_runs_powershells_arguments_as_it() {
    let args = |program: &str, args: &[&str]| super::hosted_args(program, args.iter().map(|a| a.to_string()).collect(), Some("/opt/tp".into()));
    assert_eq!(args("/opt/tp", &["-NoProfile", "-File", "a.ps1"]), ["--proxy-terminal", "-NoProfile", "-File", "a.ps1"]);
    assert_eq!(args("/opt/tp", &["open", "x"]), ["open", "x"]);
    assert_eq!(args("/usr/bin/pwsh", &["-NoProfile"]), ["-NoProfile"]);
}

/// A list's Add, AddRange, Insert and Clear, a StringBuilder's Append and a queue's Enqueue in a PowerShell function
/// change the script's object, as .NET's objects are changed for everything holding them (2026-12-10: `$urls.Add()`
/// in a function changed a copy of its own, and a Publish wrote a sitemap without its pages).
#[test]
fn a_powershell_functions_changes_to_a_list_are_seen_by_the_script() {
    let dir = temp_dir("shell");
    let script = "$urls = [System.Collections.ArrayList]@()\n$list = [System.Collections.Generic.List[string]]::new()\n$sb = [System.Text.StringBuilder]::new()\n$q = [System.Collections.Queue]::new()\nfunction Add-Node([string]$Url) { $urls.Add(@{ url = $Url }) | Out-Null; foreach ($c in 'b', 'c') { Add-Child $c } }\nfunction Add-Child([string]$Url) { $urls.Add(@{ url = $Url }) | Out-Null }\nfunction Change { $list.Add('a'); $list.AddRange([string[]]@('b', 'c')); $list.Insert(0, 'z'); [void]$sb.Append('x').Append('y'); $q.Enqueue(1) }\nAdd-Node 'a'\nChange\n\"$($urls.Count) $(($urls | ForEach-Object { $_.url }) -join ',') $($list -join ',') $($sb.ToString()) $($q.Count)\"\nfunction Clear-It { $list.Clear() }\nClear-It\n$list.Count\n";
    std::fs::write(dir.join("change.ps1"), script).unwrap();
    let (out, err, _) = run(&dir, "./change.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("3 a,b,c z,a,b,c xy 1\n0\n", ""));
}

/// In a PowerShell script, a field read from a list whose items hold lists gives every item of those lists, as
/// PowerShell's member enumeration does: `$results.Matches[0].Groups[1]` of a Select-String finding two lines is the
/// first match's group (2026-12-10: it read nothing, and a Publish's version went back to 0.0.1); in Proxy
/// Terminal's own scripts each item's list stays whole.
#[test]
fn a_powershell_field_of_a_list_gives_the_items_of_its_lists() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("Cargo.toml"), "[package]\nversion = \"0.1.57\"\n[dependencies]\nx = { version = \"1.2.3\" }\n").unwrap();
    std::fs::write(dir.join("version.ps1"), "$result = Select-String -Path Cargo.toml -Pattern 'version = \"([0-9]+)\\.([0-9]+)\\.([0-9]+)\"'\n$m = $result.Matches[0]\n\"$($result.Matches.Count) $($m.Groups[1].Value).$($m.Groups[2].Value).$([int]$m.Groups[3].Value + 1)\"\n").unwrap();
    let (out, err, _) = run(&dir, "./version.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("2 0.1.58\n", ""));
    let (out, _, _) = run(&dir, "let a = [{m: [1, 2]}, {m: [3]}]; $a.m.count");
    assert_eq!(out, "2\n");
}

/// In a PowerShell script Sort-Object and Select-Object's -First, -Last, -Skip and -SkipLast leave a null out, as
/// PowerShell does, while a .NET list's Insert, RemoveAt and Sort, and `$a, $b = ...`, keep its nulls; Proxy
/// Terminal's own `sort`, `first`, `last` and `skip` keep them too (2026-12-10: a null inside a list went through).
#[test]
fn powershell_sort_and_select_leave_nulls_out_where_lists_keep_them() {
    let dir = temp_dir("shell");
    let script = "function Show($v) { ($v | ForEach-Object { if ($null -eq $_) { 'N' } else { $_ } }) -join ',' }\n\
        Show (@(2, $null, 1) | Sort-Object)\n\
        Show (@($null, 1, 2) | Select-Object -First 2)\n\
        Show (@(1, 2, $null) | Select-Object -Last 2)\n\
        Show (@($null, 1, $null, 2) | Select-Object -Skip 1)\n\
        Show (@(1, $null, 2, 3) | Select-Object -SkipLast 1)\n\
        $l = [System.Collections.Generic.List[object]]::new(); $l.Add(1); $l.Add($null); $l.Add(2)\n\
        $l.Insert(1, 9); Show $l\n\
        $l.RemoveAt(0); Show $l\n\
        $a, $b = 1, $null, 2; Show $b\n";
    std::fs::write(dir.join("nulls.ps1"), script).unwrap();
    let (out, err, _) = run(&dir, "./nulls.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("1,2\n1,2\n1,2\n2\n1,2\n1,9,N,2\n9,N,2\nN,2\n", ""));
    let (out, _, _) = run(&dir, "let a = [2, null, 1]; $a | sort | len; $a | first 2 | len; $a | last 2 | len; $a | skip 1 | len");
    assert_eq!(out, "3\n2\n2\n2\n");
}

/// A match's Groups are a collection PowerShell enumerates, so `.Matches.Groups[1]` of Select-String's result is the
/// first match's group 1 (2026-12-10: it was nothing, and the page reading the crate's version found none).
#[test]
fn a_matchs_groups_are_enumerated_as_powershell_enumerates_them() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("Cargo.toml"), "[package]\nversion = \"2.3.4\"\n").unwrap();
    let script = "$m = Select-String -Path 'Cargo.toml' -Pattern '^version = \"(.+)\"' | Select-Object -First 1\n\
        $m.Matches.Groups.Count\n\
        $m.Matches.Groups[1].Value\n\
        @($m.Matches[0].Groups).Count\n\
        $m.Matches[0].Groups.Count\n";
    std::fs::write(dir.join("version.ps1"), script).unwrap();
    let (out, err, _) = run(&dir, "./version.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("2\n2.3.4\n2\n2\n", ""));
}

/// [WildcardPattern]'s Escape, Unescape and ContainsWildcardCharacters give what PowerShell's give: a backtick before
/// each of ` * ? [ ], taken out again only before those, and whether a special character is left unescaped.
#[test]
fn wildcard_patterns_are_escaped_and_unescaped_as_in_powershell() {
    let dir = temp_dir("shell");
    let script = "[WildcardPattern]::Escape('a*b?c[d]e`f g')\n\
        [WildcardPattern]::Unescape('a`*b`?c`[d`]e``f`g h`')\n\
        'a[b', 'a`*b', 'ab', 'a]b', 'a``*b' | ForEach-Object { [WildcardPattern]::ContainsWildcardCharacters($_) }\n";
    std::fs::write(dir.join("wild.ps1"), script).unwrap();
    let (out, err, _) = run(&dir, "./wild.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("a`*b`?c`[d`]e``f g\na*b?c[d]e`f`g h`\nTrue\nFalse\nFalse\nTrue\nTrue\n", ""));
}

/// A command in parentheses that puts out nothing, as a line of its own, puts out nothing, while `$null` on a line puts
/// out a null, as in PowerShell (2026-12-10: a function's void `[IO.File]::Copy` line put a null before its value, so
/// a test's temporary folder became "  /tmp/..." and pwsh couldn't start in it).
#[test]
fn a_command_putting_out_nothing_in_parentheses_puts_out_no_null() {
    let dir = temp_dir("shell");
    let script = "function New-Thing { [System.IO.File]::WriteAllText((Join-Path $PSScriptRoot 'a.txt'), 'a'); [System.IO.File]::Copy((Join-Path $PSScriptRoot 'a.txt'), (Join-Path $PSScriptRoot 'b.txt'), $true); 'made' }\n\
        function Get-Null { $null; 'r' }\n\
        \"$(@(New-Thing).Count) $(@(Get-Null).Count)\"\n";
    std::fs::write(dir.join("void.ps1"), script).unwrap();
    let (out, err, _) = run(&dir, "./void.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("1 2\n", ""));
    let (out, _, _) = run(&dir, "fn f() { (save -f c.txt \"a\"); \"r\" }; f | to-json --compress");
    assert_eq!(out, "\"r\"\n");
}

/// A command of the shell's own followed by `each`es sends each value on as it comes, programs' lines too, as
/// PowerShell's pipeline does (2026-12-10: a Publish's long UI test run showed nothing until it ended, and looked
/// hung); what it puts out after a value is seen after that value's `each`.
#[test]
fn values_go_down_a_pipeline_of_eaches_as_they_come() {
    let dir = temp_dir("shell");
    let (out, err, _) = run(&dir, "run { echo 1; print mid; both; echo 2 } | each { \"got $it\" } | each { print $it }");
    assert_eq!((out.as_str(), err.as_str()), ("got 1\nmid\ngot to-out\ngot 2\n", "to-err\n"));
    std::fs::write(dir.join("check.ps1"), "function Invoke-Check([scriptblock]$Command) { & ([scriptblock]::Create(\"$Command 2>&1\")) | ForEach-Object { \"seen $_\" } | Out-Host; \"code $LASTEXITCODE\" }\nInvoke-Check { Write-Output 'a'; Write-Host 'between'; both; fail 3 }\n").unwrap();
    let (out, _, _) = run(&dir, "./check.ps1");
    assert_eq!(out, "seen a\nbetween\nseen to-out\nseen to-err\nseen failing\ncode 3\n");
}

/// A bare pattern matches files by what's written bare: text from a variable, a command or quotes in the same word
/// matches only itself (`*-$name` with `$name` holding `*` once matched every file with a `-`, as `rm` would remove).
#[test]
fn data_in_a_pattern_matches_only_itself() {
    let dir = temp_dir("shell");
    for name in ["a-x.txt", "b-y.txt", "c-[1].txt", "c-1.txt"] {
        std::fs::write(dir.join(name), "").unwrap();
    }
    let (out, _, _) = run(&dir, "let name = '*'; git add *-$name; let name = 'x.txt'; git add *-$name; let n = '[1]'; git add c-$n*; git add c-\"[1]\"*; git add *-?.txt");
    assert_eq!(out, "git add *-*\ngit add a-x.txt\ngit add c-[1].txt\ngit add c-[1].txt\ngit add a-x.txt b-y.txt c-1.txt\n");
}

/// Whole numbers past their range, and text repeated past memory, are errors or floats, not a crash (the smallest
/// whole number divided by -1, its remainder or its negative panicked, as did a range across every whole number).
#[test]
fn arithmetic_at_the_edges_doesnt_crash() {
    let min = i64::MIN;
    assert_eq!(out(&format!("({min}) / -1; ({min}) % -1; 7 % -1; let m = -9223372036854775807 - 1; let v = 0 + -$m; $v")), "9223372036854776000\n0\n0\n9223372036854776000\n");
    let (_, err, code) = run(&temp_dir("shell"), &format!("({min})..9223372036854775807"));
    assert!(err.contains("at most") && code == 1, "{err}");
    let (_, err, code) = run(&temp_dir("shell"), "\"ab\" * 9223372036854775807");
    assert!(err.contains("longer than") && code == 1, "{err}");
}

/// A date moved past the years 1 to 9999 is an error, not an overflow.
#[test]
fn a_date_moved_past_its_range_is_an_error() {
    let (_, err, code) = run(&temp_dir("shell"), "let d = (date-set --year 9999 --month 12 --day 31); $d + (span --days 2)");
    assert!(err.contains("outside the years 1 to 9999") && code == 1, "{err}");
    let (_, err, _) = run(&temp_dir("shell"), "let d = (date-set --year 2026 --month 1 --day 1); ($d + (span --seconds 1e300)).year");
    assert!(err.contains("outside the years"), "{err}");
}

/// A `catch` took Ctrl+C (or a job's stop) as an error it could handle, so `try { long loop } catch {}`, as a retrying
/// loop has, couldn't be stopped: the interruption is no error a `catch` takes, though a `finally` still runs.
#[test]
fn an_interrupt_isnt_caught_but_finally_runs() {
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let pressed = flag.clone();
    let played = programs().with("press-ctrl-c", move |_, _, _, _| {
        pressed.store(true, std::sync::atomic::Ordering::SeqCst);
        0
    });
    let (mut shell, out, err) = shell_in(&temp_dir("try-interrupt"), played);
    shell.interrupted = flag;
    let code = shell.run_source("try { press-ctrl-c; print never } catch { print caught } finally { print finally }\nprint after");
    assert_eq!((out.text().as_str(), code), ("finally\n", 1), "{}", err.text());
    assert!(err.text().contains("Interrupted"), "{}", err.text());
    // (A loop retrying in a try stops at the first)
    let code = shell.run_source("let n = 0\nwhile $n < 3 { let n = $n + 1; try { press-ctrl-c; let x = 1 } catch { print caught } }\nprint $n");
    assert_eq!((out.text().as_str(), code), ("finally\n", 1), "{}", err.text());
}

/// `$os` (and PowerShell's $IsLinux, $IsWindows and $IsMacOS made from it) was the system the shell was built for,
/// not the computer's it was told it runs on, so a test played on another computer saw the one it ran on.
#[test]
fn os_is_the_computers_the_shell_runs_on() {
    for os in ["windows", "macos", "linux"] {
        let mut played = programs();
        played.os = os;
        let (mut shell, out, err) = shell_in(&temp_dir("os"), played);
        shell.run_source("echo $os");
        assert_eq!((out.text(), err.text()), (format!("{os}\n"), String::new()));
    }
}

/// Environment variable names were matched in any case when proxsh was built for Windows, not when the computer it
/// runs on is Windows, so a played Linux on a Windows computer found `path` as `PATH` and the reverse.
#[test]
fn environment_names_match_in_any_case_on_windows_only() {
    for (os, any_case) in [("windows", true), ("linux", false), ("macos", false)] {
        let mut played = programs();
        played.os = os;
        let (mut shell, _, _) = shell_in(&temp_dir("env-case"), played);
        shell.set_env("Proxsh_Case", "one".into());
        assert_eq!(shell.env_var("PROXSH_CASE").is_some(), any_case, "{os}");
        shell.set_env("PROXSH_CASE", "two".into());
        let kept: Vec<&str> = shell.env().iter().filter(|(k, _)| k.eq_ignore_ascii_case("proxsh_case")).map(|(_, v)| v.as_str()).collect();
        assert_eq!(kept, if any_case { vec!["two"] } else { vec!["one", "two"] }, "{os}");
        shell.remove_env("proxsh_case");
        assert_eq!(shell.env_var("Proxsh_Case").is_none(), any_case, "{os}");
    }
}

/// A module's command was looked for in PSModulePath's folders divided as the system proxsh was built for divides
/// them, so a played Windows on another computer read `a;b` as one folder.
#[test]
fn modules_load_from_the_folders_divided_as_the_computer_divides_them() {
    let dir = temp_dir("autoload-list");
    let (first, second) = (dir.join("first"), dir.join("second"));
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(second.join("Thing")).unwrap();
    std::fs::write(second.join("Thing").join("Thing.psm1"), "function Get-ProxshThing { 'thing' }\n").unwrap();
    let mut played = programs();
    played.os = "windows";
    let (mut shell, _, _) = shell_in(&dir, played);
    shell.set_env("PSModulePath", format!("{};{}", crate::value::path_text(&first), crate::value::path_text(&second)));
    assert!(shell.autoload("Get-ProxshThing"));
}

/// The time a date is shown at, from a line ending in AM or PM: the space before them.
fn space_before_am_pm(line: &str) -> Option<char> {
    let rest = line.strip_suffix("AM").or_else(|| line.strip_suffix("PM"))?;
    rest.chars().last()
}

/// A date shown on its own, and Export-Alias's header, had the space before AM or PM of the system proxsh was built
/// for, not of the computer it runs on (.NET writes a narrow one on Linux and macOS, a plain one on Windows).
#[test]
fn dates_are_shown_as_the_computer_the_shell_runs_on_shows_them() {
    for (os, space) in [("windows", ' '), ("linux", '\u{202f}'), ("macos", '\u{202f}')] {
        let shell_on = || {
            let mut played = programs();
            played.os = os;
            shell_in(&temp_dir("date-space"), played)
        };
        let (mut shell, out, err) = shell_on();
        let was = crate::value::set_powershell_text(true);
        shell.run_source("date");
        crate::value::set_powershell_text(was);
        assert_eq!(err.text(), "", "{os}");
        let text = out.text();
        let shown = text.lines().find(|l| !l.is_empty()).unwrap_or_default();
        assert_eq!(space_before_am_pm(shown), Some(space), "{os}: {shown:?}");
        let (mut shell, _, err) = shell_on();
        shell.run_source("ps-alias set np notepad\nps-alias export --name np a.csv");
        assert_eq!(err.text(), "", "{os}");
        let bytes = std::fs::read(shell.cwd.join("a.csv")).unwrap();
        let utf16: Vec<u16> = bytes[2..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let header = String::from_utf16_lossy(&utf16);
        let line = header.lines().find(|l| l.starts_with("# Date/Time : ")).unwrap_or_default();
        assert_eq!(space_before_am_pm(line), Some(space), "{os}: {line:?}");
    }
}

/// Proxy Terminal's own scripts keep values as values: a list or map held by two variables, an item and a function's
/// parameter is copied when one of them is changed, so the others keep what they had (translated PowerShell shares
/// them instead).
#[test]
fn values_in_proxy_terminals_own_scripts_are_copied_when_changed() {
    let script = "let a = {x: {y: 1}, l: [1, 2]}\nlet b = $a\nlet b.x.y = 2\nlet b.l[0] = 9\nlet b.l += [3]\necho $a.x.y ($a.l | join ,) $b.x.y ($b.l | join ,)\nlet items = [{d: false}]\nfor i in $items { let i.d = true }\necho $items[0].d\nfn set-it(h) { let h.X = 9 }\nlet m = {}\nset-it $m\necho ($m.X == null)\nlet l = [1]\nlet l2 = $l\nvar-set l2 += ([2])\nvar-shift l2 | ignore\necho ($l | join ,) ($l2 | join ,)\nlet c = {k: {v: 1}}\nlet c2 = $c\nvar-set c2 \"k\" \"v\" = 5\necho $c.k.v $c2.k.v";
    assert_eq!(out(script), "1 1,2 2 9,2,3\nfalse\ntrue\n1 2\n1 5\n");
}

#[test]
fn a_rest_parameter_takes_what_no_other_does() {
    let dir = temp_dir("rest-parameter");
    let (out, err, _) = run(&dir, "fn tool(name, ...rest, --loud) { \"$name $loud $(($rest | join \"|\")) $(($args | len))\" }; tool build a b --loud c; tool build; tool build --rest x");
    assert_eq!((out.as_str(), err.as_str()), ("build true a|b|c 0\nbuild false  0\nbuild false x 0\n", ""));
}

/// 2026-12-15: `"$env.NAME"` wrote the whole environment, with any token in it, then `.NAME`.
#[test]
fn text_takes_one_environment_variable_never_all_of_them() {
    assert_eq!(out("export GREETING=hi; export KEY=secret; echo \"$env.GREETING, ${env.GREETING}s $env.GREETING.txt [$env.MISSING] \\$env\"; echo $env.GREETING"), "hi, his hi.txt [] $env\nhi\n");
    for script in ["echo \"$env\"", "echo \"${env}\"", "echo \"$env:KEY\"", "echo \"$env.\"", "echo $env:KEY", "echo x$env", "\"a $env b\""] {
        let (out, err, code) = run(&temp_dir("shell"), &format!("export KEY=secret\n{script}"));
        assert_eq!(out, "", "{script}");
        assert!(code != 0 && err.contains("needs a variable's name after $env in text") && !err.contains("secret"), "{script}: {err}");
    }
    // (A variable named as one of the shell's own was never read: $env was the environment all the same)
    for script in ["let env = 1", "global env = 1", "fn f(env) { }", "params(--env)", "for env in [1] { }", "try { } catch env { }"] {
        let (_, err, code) = run(&temp_dir("shell"), script);
        assert!(code != 0 && err.contains("can't name a variable 'env': $env is the environment"), "{script}: {err}");
    }
    let (_, err, _) = run(&temp_dir("shell"), "let os = \"mine\"");
    assert!(err.contains("can't name a variable 'os': $os is the shell's own"), "{err}");
}

/// 2026-12-15: a parameter with a dash in its name couldn't be read: `$dry-run` is `$dry` and the text `-run`.
#[test]
fn a_parameter_with_a_dash_is_read_with_an_underscore() {
    let dir = temp_dir("shell");
    std::fs::write(dir.join("s.proxsh"), "params(--dry-run, out-dir = \"d\")\necho \"$dry_run $out_dir\"\nif $dry_run { echo dry }\n").unwrap();
    let (out, err, _) = run(&dir, "./s.proxsh --dry-run --out-dir x; ./s.proxsh; fn f(a, --no-color) { echo \"$a $no_color\" }; f --no-color 1; f 2");
    assert_eq!((out.as_str(), err.as_str()), ("true x\ndry\nfalse d\n1 true\n2 false\n", ""));
}

#[test]
fn parameters_have_other_names_defaults_for_flags_and_places() {
    let script = "fn f(target|t, out-dir|o = \"d\", --force|f, --color = true; target) { echo \"$target $out_dir $force $color\" }; ";
    assert_eq!(out(&format!("{script}f a; f -t b -o x -f; f a --color:false")), "a d false true\nb x true true\na d false false\n");
    for (call, why) in [("f a b", "f: no parameter takes 'b'"), ("f a --nope", "f: no parameter takes '--nope'"), ("f a -nope", "f: no parameter takes '-nope'")] {
        let (shown, err, code) = run(&temp_dir("shell"), &format!("{script}{call}"));
        assert!(shown.is_empty() && code != 0 && err.contains(why), "{call}: {err}");
    }
    assert_eq!(out("fn g(a, b, c; c, a) { echo \"$a $b $c\" }; g 1 2 --b 3"), "2 3 1\n");
    let (_, err, _) = run(&temp_dir("shell"), "fn h(;) { echo ran }; h; h 1");
    assert!(err.contains("h: no parameter takes '1'"), "{err}");
    let (_, err, _) = run(&temp_dir("shell"), "fn h(a; b) { }");
    assert!(err.contains("has no parameter 'b' to fill by place"), "{err}");
}
