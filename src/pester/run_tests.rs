//! The tests of Invoke-Pester: the run's order and scopes, what it writes, its filters, and the results it gives.

use super::super::tests::{RESULTS, pester, untimed};
use crate::testing::{programs, shell_in, temp_dir};

/// A run with Detailed output of the folder's test files.
const DETAILED: &str = "$c = New-PesterConfiguration\n$c.Run.Path = '.'\n$c.Output.Verbosity = 'Detailed'\nInvoke-Pester -Configuration $c\n";

#[test]
fn set_ups_run_outer_first_and_clean_ups_inner_first_each_test_in_a_scope_of_its_own() {
    let dir = temp_dir("run-order");
    let tests = "BeforeAll { $log = [System.Collections.Generic.List[string]]::new(); function Get-Top { 'top' } }\nDescribe 'Order' {\n    BeforeAll { $log.Add('all'); $shared = 1 }\n    BeforeEach { $log.Add('each') }\n    AfterEach { $log.Add('after-each') }\n    Context 'Inner' {\n        BeforeEach { $log.Add('inner-each') }\n        AfterEach { $log.Add('inner-after') }\n        It 'sees the set-ups' { $log.Add('it'); $log -join ',' | Should -Be 'all,each,inner-each,it' }\n    }\n    It 'sees the clean-ups' { $log -join ',' | Should -Be 'all,each,inner-each,it,inner-after,after-each,each' }\n    It 'changes its own copy' { $shared = 2; $mine = 'x'; $shared | Should -Be 2 }\n    It 'sees the block''s' { $shared | Should -Be 1; $mine | Should -BeNullOrEmpty; Get-Top | Should -Be 'top' }\n}\n";
    let (out, err) = pester(&dir, &[("O.Tests.ps1", tests)], RESULTS);
    assert_eq!(err, "");
    assert_eq!(out, "Order.sees the clean-ups | Passed | \nOrder.changes its own copy | Passed | \nOrder.sees the block's | Passed | \nOrder.Inner.sees the set-ups | Passed | \n");
}

#[test]
fn what_discovery_sets_is_gone_by_the_run() {
    let dir = temp_dir("run-discovery");
    let tests = "BeforeDiscovery { $wanted = $true }\n$atDiscovery = 'seen'\nfunction Get-Discovered { 'x' }\nDescribe 'D' {\n    if ($wanted) { It 'is made when discovery says so' { $atDiscovery | Should -BeNullOrEmpty } }\n    It 'has no discovery function' { { Get-Discovered } | Should -Throw }\n}\n";
    let (out, _) = pester(&dir, &[("D.Tests.ps1", tests)], RESULTS);
    assert_eq!(out, "D.is made when discovery says so | Passed | \nD.has no discovery function | Passed | \n");
}

#[test]
fn a_missing_command_fails_its_test_where_other_errors_dont() {
    let dir = temp_dir("run-errors");
    let tests = "Describe 'E' {\n    It 'writes an error' { Write-Error 'soft' -ErrorAction SilentlyContinue; 1 | Should -Be 1 }\n    It 'calls a missing command' { Get-NothingAtAll; 1 | Should -Be 1 }\n    It 'throws' { throw 'broke' }\n}\n";
    let (out, _) = pester(&dir, &[("E.Tests.ps1", tests)], DETAILED);
    let file = crate::value::path_text(&dir.join("E.Tests.ps1"));
    assert!(out.contains("  [+] writes an error T\n"), "{out}");
    assert!(out.contains(&format!("  [-] calls a missing command T\n   CommandNotFoundException: The term 'Get-NothingAtAll' is not recognized as a name of a cmdlet, function, script file, or executable program.\n   Check the spelling of the name, or if a path was included, verify that the path is correct and try again.\n   at <ScriptBlock>, {file}:3\n")), "{out}");
    assert!(out.contains(&format!("  [-] throws T\n   RuntimeException: broke\n   at <ScriptBlock>, {file}:4\n")), "{out}");
}

#[test]
fn detailed_output_names_each_block_and_test_as_pester_does() {
    let dir = temp_dir("run-detailed");
    let tests = "Describe 'Math' {\n    It 'adds' { 1 + 1 | Should -Be 2 }\n    It 'fails' { 1 | Should -Be 3 }\n    Context 'inner' {\n        It 'is skipped' -Skip { 1 | Should -Be 2 }\n    }\n}\nDescribe 'Second' { It 'passes' { } }\n";
    let (out, err) = pester(&dir, &[("M.Tests.ps1", tests)], DETAILED);
    let file = crate::value::path_text(&dir.join("M.Tests.ps1"));
    assert_eq!(err, "");
    assert_eq!(
        out,
        format!(
            "Pester run by Proxy Terminal\n\nRunning tests from 1 files.\n\nRunning tests from '{file}'\nDescribing Math\n  [+] adds T\n  [-] fails T\n   Expected 3, but got 1.\n   at It 'fails' {{ 1 | Should -Be 3 }}, {file}:3\n Context inner\n   [!] is skipped T\n\nDescribing Second\n  [+] passes T\nTests completed in T\nTests Passed: 2, Failed: 1, Skipped: 1, Inconclusive: 0, NotRun: 0\n"
        )
    );
}

#[test]
fn normal_output_names_failures_by_their_full_name_and_files_that_pass() {
    let dir = temp_dir("run-normal");
    let files = [("A.Tests.ps1", "Describe 'A' { It 'fails' { 1 | Should -Be 2 } }\n"), ("B.Tests.ps1", "Describe 'B' { It 'passes' { } }\n")];
    let (out, _) = pester(&dir, &files, "Invoke-Pester -Path .\n");
    let a = crate::value::path_text(&dir.join("A.Tests.ps1"));
    let b = crate::value::path_text(&dir.join("B.Tests.ps1"));
    assert_eq!(
        out,
        format!("\nRunning tests from 2 files.\n[-] A.fails T\n Expected 2, but got 1.\n at Describe 'A' {{ It 'fails' {{ 1 | Should -Be 2 }} }}, {a}:1\n[+] {b} T (1 test)\nTests completed in T\nTests Passed: 1, Failed: 1, Skipped: 0, Inconclusive: 0, NotRun: 0\n")
    );
    let (out, _) = pester(&dir, &[], "Invoke-Pester -Path . -Output None\n");
    assert_eq!(out, "");
}

#[test]
fn a_failed_before_all_fails_its_tests_and_an_after_all_its_block() {
    let dir = temp_dir("run-block-fail");
    let tests = "Describe 'Setup' {\n    BeforeAll { throw 'setup broke' }\n    It 'never runs' { }\n}\nDescribe 'Teardown' {\n    It 'passes' { }\n    AfterAll { throw 'teardown broke' }\n}\n";
    let (out, _) = pester(&dir, &[("B.Tests.ps1", tests)], DETAILED);
    let file = crate::value::path_text(&dir.join("B.Tests.ps1"));
    assert!(out.contains(&format!("Describing Setup\n[-] Describe Setup failed\n  RuntimeException: setup broke\n  at <ScriptBlock>, {file}:2\n  [-] Setup.never runs\n")), "{out}");
    assert!(out.contains(&format!("  [+] passes T\n[-] Describe Teardown failed\n  RuntimeException: teardown broke\n  at <ScriptBlock>, {file}:7\n")), "{out}");
    assert!(out.contains("Tests Passed: 1, Failed: 1, Skipped: 0, Inconclusive: 0, NotRun: 0\nBeforeAll \\ AfterAll failed: 2\n  - Setup\n  - Teardown\n"), "{out}");
}

/// AfterAll runs when its BeforeAll failed, as Pester's does, so what the set-up made is cleaned up: it was skipped.
#[test]
fn an_after_all_runs_when_its_before_all_fails() {
    let dir = temp_dir("run-after-all");
    let tests = "Describe 'Setup' {\n    BeforeAll { Set-Content -Path (Join-Path $PSScriptRoot 'made.txt') -Value 'x'; throw 'setup broke' }\n    It 'never runs' { }\n    AfterAll { Remove-Item -Path (Join-Path $PSScriptRoot 'made.txt') }\n}\n";
    let (out, _) = pester(&dir, &[("A.Tests.ps1", tests)], RESULTS);
    assert_eq!(out, "Setup.never runs | Failed | \n");
    assert!(!dir.join("made.txt").exists(), "AfterAll didn't clean up");
}

#[test]
fn a_file_whose_discovery_fails_is_a_failed_container() {
    let dir = temp_dir("run-container");
    let files = [("Broken.Tests.ps1", "Describe 'Broken' {\n    throw 'discovery broke'\n}\n"), ("Fine.Tests.ps1", "Describe 'Fine' { It 'passes' { } }\n")];
    let script = "$r = Invoke-Pester -Path . -PassThru -Output Normal\n\"$($r.Result) $($r.FailedContainersCount) $(@($r.Containers | Where-Object { \"$($_.Result)\" -eq 'Failed' }).Count)\"\n";
    let (out, _) = pester(&dir, &files, script);
    let broken = crate::value::path_text(&dir.join("Broken.Tests.ps1"));
    assert!(out.contains(&format!("[-] Discovery in {broken} failed with:\nRuntimeException: discovery broke\nat <ScriptBlock>, {broken}:2\n")), "{out}");
    assert!(out.ends_with(&format!("Container failed: 1\n  - {broken}\nFailed 1 1\n")), "{out}");
}

#[test]
fn filters_choose_tests_by_full_name_as_written_or_by_line() {
    let dir = temp_dir("run-filters");
    let tests = "Describe 'Alpha' {\n    It 'one' { }\n    Context 'Beta' {\n        It 'two' { }\n    }\n    It 'case <n>' -ForEach @(@{ n = 'x' }) { }\n}\n";
    let file = crate::value::path_text(&dir.join("F.Tests.ps1"));
    let run = |filter: &str| {
        let script = format!("$c = New-PesterConfiguration\n$c.Run.Path = '.'\n$c.Run.PassThru = $true\n$c.Output.Verbosity = 'None'\n{filter}\n$r = Invoke-Pester -Configuration $c\n($r.Tests | ForEach-Object {{ \"$($_.ExpandedName)=$($_.Result)\" }}) -join ', '\n");
        pester(&dir, &[("F.Tests.ps1", tests)], &script).0
    };
    assert_eq!(run("$c.Filter.FullName = '*Beta*', 'Alpha.one'"), "one=Passed, case <n>=NotRun, two=Passed\n");
    assert_eq!(run("$c.Filter.FullName = '*case x*'"), "one=NotRun, case <n>=NotRun, two=NotRun\n");
    assert_eq!(run("$c.Filter.FullName = '*case <n>*'"), "one=NotRun, case x=Passed, two=NotRun\n");
    assert_eq!(run(&format!("$c.Filter.Line = '{file}:3'")), "one=NotRun, case <n>=NotRun, two=Passed\n");
    assert_eq!(run(&format!("$c.Filter.Line = '{file}:2'")), "one=Passed, case <n>=NotRun, two=NotRun\n");
}

/// The results give what Task Proxy's Tests page reads of each test: its file, line, blocks, name, result, time,
/// message and where it failed.
#[test]
fn the_results_read_as_pesters_do() {
    let dir = temp_dir("run-results");
    let tests = "Describe 'Build' {\n    Context 'Zip' {\n        It 'writes it' { }\n        It 'signs it' { 1 | Should -Be 2 }\n        It 'later' -Skip { }\n    }\n}\n";
    let script = "$c = New-PesterConfiguration\n$c.Run.Path = '.'\n$c.Run.PassThru = $true\n$c.Output.Verbosity = 'None'\n$r = Invoke-Pester -Configuration $c\nConvertTo-Json -Depth 5 -Compress -InputObject @($r.Tests | ForEach-Object { [ordered]@{ file = $_.ScriptBlock.File; line = $_.StartLine; blocks = @($_.Path | Select-Object -SkipLast 1); name = $_.ExpandedName; result = \"$($_.Result)\"; message = $(if ($_.ErrorRecord) { \"$($_.ErrorRecord[0])\" }); trace = $(if ($_.ErrorRecord) { \"$($_.ErrorRecord[0].ScriptStackTrace)\" }) } })\n\"$($r.Result) $($r.PassedCount) $($r.FailedCount) $($r.SkippedCount) $($r.NotRunCount) $($r.TotalCount)\"\n";
    let (out, err) = pester(&dir, &[("Build.Tests.ps1", tests)], script);
    assert_eq!(err, "");
    let file = crate::value::path_text(&dir.join("Build.Tests.ps1"));
    let json = crate::json::write(&crate::value::Value::Str(file.clone()), false);
    // (The trace is JSON text too, its path's `\` escaped as the file's is: 2026-12-10, it was put in as written, so
    // a Windows path didn't match)
    let trace = crate::json::write(&crate::value::Value::Str(format!("at <ScriptBlock>, {file}: line 4")), false);
    assert_eq!(
        out,
        format!(
            "[{{\"file\":{json},\"line\":3,\"blocks\":[\"Build\",\"Zip\"],\"name\":\"writes it\",\"result\":\"Passed\",\"message\":null,\"trace\":null}},{{\"file\":{json},\"line\":4,\"blocks\":[\"Build\",\"Zip\"],\"name\":\"signs it\",\"result\":\"Failed\",\"message\":\"Expected 2, but got 1.\",\"trace\":{trace}}},{{\"file\":{json},\"line\":5,\"blocks\":[\"Build\",\"Zip\"],\"name\":\"later\",\"result\":\"Skipped\",\"message\":null,\"trace\":null}}]\nFailed 1 1 1 0 3\n"
        )
    );
}

#[test]
fn skip_run_only_discovers_leaving_names_as_written() {
    let dir = temp_dir("run-skip");
    let tests = "Describe 'D' { It 'case <n>' -ForEach @(@{ n = 1 }, @{ n = 2 }) { throw 'ran' } }\n";
    let script = "$c = New-PesterConfiguration\n$c.Run.Path = '.'\n$c.Run.SkipRun = $true\n$c.Run.PassThru = $true\n$c.Output.Verbosity = 'None'\n$r = Invoke-Pester -Configuration $c\n$r.Tests | ForEach-Object { \"$($_.ExpandedName) $($_.Result) $($_.StartLine)\" }\n";
    let (out, _) = pester(&dir, &[("S.Tests.ps1", tests)], script);
    assert_eq!(out, "case <n> NotRun 1\ncase <n> NotRun 1\n");
}

#[test]
fn a_failed_run_throws_or_exits_when_told_to_and_sets_the_exit_code() {
    let dir = temp_dir("run-end");
    let files = [("F.Tests.ps1", "Describe 'F' { It 'fails' { 1 | Should -Be 2 }; It 'also' { throw 'x' } }\n")];
    let script = "$c = New-PesterConfiguration\n$c.Run.Path = '.'\n$c.Run.Throw = $true\n$c.Output.Verbosity = 'None'\ntry { Invoke-Pester -Configuration $c } catch { \"caught: $_\" }\n$c.Run.Throw = $false\nInvoke-Pester -Configuration $c\n\"code $LASTEXITCODE\"\n$c.Run.Exit = $true\nInvoke-Pester -Configuration $c\n'not here'\n";
    let (out, _) = pester(&dir, &files, script);
    assert_eq!(out, "caught: Pester run failed, because 2 tests failed\ncode 2\n");
}

#[test]
fn a_test_drive_is_a_folder_for_each_block() {
    let dir = temp_dir("run-drive");
    let tests = "Describe 'Drive' {\n    BeforeAll { Set-Content -Path (Join-Path $TestDrive 'in.txt') -Value 'hello' }\n    It 'reads it' { Get-Content (Join-Path $TestDrive 'in.txt') | Should -Be 'hello'; $global:drive = $TestDrive }\n}\n";
    let script = format!("$env:TMPDIR = '{}'\n{RESULTS}Test-Path $global:drive\n", crate::value::path_text(&dir));
    let (out, _) = pester(&dir, &[("tests/D.Tests.ps1", tests)], &script);
    assert_eq!(out, "Drive.reads it | Passed | \nFalse\n");
}

#[test]
fn a_test_file_it_cant_translate_fails_as_a_container_without_powershell() {
    let dir = temp_dir("run-refused");
    let files = [("Odd.Tests.ps1", "Describe 'Odd' { It 'listens' { [System.Net.HttpListener]::new() } }\n"), ("Fine.Tests.ps1", "Describe 'Fine' { It 'passes' { } }\n")];
    let script = "$r = Invoke-Pester -Path . -PassThru -Output None\n\"$($r.Result) $($r.PassedCount) $(@($r.Containers)[1].Result) $(@(@($r.Containers)[1].ErrorRecord)[0])\"\n";
    let (out, _) = pester(&dir, &files, script);
    let odd = crate::value::path_text(&dir.join("Odd.Tests.ps1"));
    assert_eq!(out, format!("Failed 1 Failed can't run {odd} without PowerShell: line 1: [System.Net.HttpListener]::new() isn't translated\n"));
}

/// With PowerShell installed, a setting the runner hasn't (which can be one for the whole run, as CodeCoverage is) hands
/// the whole run to PowerShell's own Pester, given the configuration and read back for the results.
#[test]
fn a_setting_the_runner_hasnt_hands_the_whole_run_to_powershells_pester() {
    let dir = temp_dir("run-pwsh");
    std::fs::write(dir.join("Fine.Tests.ps1"), "Describe 'Fine' { It 'passes' { } }\n").unwrap();
    let script = format!("$env:TMPDIR = '{}'\n$c = New-PesterConfiguration -Hashtable @{{ Run = @{{ Path = '.'; PassThru = $true }}; CodeCoverage = @{{ Enabled = $true }} }}\n$r = Invoke-Pester -Configuration $c\n\"$($r.Result) $($r.PassedCount) $($r.Tests[0].ExpandedPath) $($r.Tests[0].StartLine)\"\n", crate::value::path_text(&dir));
    std::fs::write(dir.join("run.ps1"), script).unwrap();
    let env_dir = dir.clone();
    let system = programs().with("pwsh", move |spawn, _, out, _| {
        let script = &spawn.args[3];
        let config = script.split("-LiteralPath '").nth(1).and_then(|r| r.split('\'').next()).unwrap();
        let result = script.rsplit("-LiteralPath '").next().and_then(|r| r.split('\'').next()).unwrap();
        let given = std::fs::read_to_string(config).unwrap();
        assert!(given.contains("\"Path\":\".\"") && given.contains("\"CodeCoverage\":{\"Enabled\":true"), "{given}");
        let file = crate::value::path_text(&env_dir.join("Fine.Tests.ps1"));
        let json = format!("{{\"ms\": 5, \"failedBlocks\": [], \"tests\": [{{\"template\": \"passes\", \"name\": \"passes\", \"path\": [\"Fine\", \"passes\"], \"expanded\": \"Fine.passes\", \"result\": \"Passed\", \"file\": {}, \"line\": 1, \"ms\": 3, \"errors\": []}}], \"containers\": [{{\"file\": {}, \"result\": \"Passed\", \"ms\": 5, \"errors\": []}}]}}", crate::json::quote(&file), crate::json::quote(&file));
        std::fs::write(result, format!("\u{feff}{json}")).unwrap();
        let _ = writeln!(out, "Pester itself ran");
        0
    });
    let (mut shell, out, err) = shell_in(&dir, system);
    let code = shell.run_file(&dir.join("run.ps1"), Vec::new());
    assert_eq!((untimed(&out.text()).as_str(), err.text().as_str(), code), ("Pester itself ran\nPassed 1 Fine.passes 1\n", "proxsh: the Pester run can't be fully converted from PowerShell:\n  Pester's CodeCoverage.Enabled isn't followed by Proxy Terminal's runner\nproxsh: running it with pwsh instead.\n", 0));
}

/// What PowerShell's Pester wrote back of the files it ran (B ran, D's discovery failed), as the played pwsh writes it.
fn played_results(b: &str, d: &str) -> String {
    let (bq, dq) = (crate::json::quote(b), crate::json::quote(d));
    let at_b = crate::json::quote(&format!("at It 'fails' {{ [System.Net.HttpListener]::new() | Should -BeNullOrEmpty }}, {b}:5"));
    let trace_b = crate::json::quote(&format!("at Test-AssertionResult, /m/Pester/Pester.psm1: line 15064\nat <ScriptBlock>, {b}: line 5"));
    let at_d = crate::json::quote(&format!("at <ScriptBlock>, {d}:2"));
    let trace_d = crate::json::quote(&format!("at <ScriptBlock>, {d}: line 2"));
    let fails = format!("{{\"test\": true, \"template\": \"fails\", \"name\": \"fails\", \"line\": 5, \"result\": \"Failed\", \"ran\": true, \"ms\": 1, \"errors\": [{{\"message\": \"Expected $null or empty, but got System.Net.HttpListener.\", \"trace\": {trace_b}, \"lines\": [\"Expected $null or empty, but got System.Net.HttpListener.\", {at_b}]}}]}}");
    let odd = format!("{{\"test\": false, \"template\": \"Odd\", \"name\": \"Odd\", \"line\": 4, \"ms\": 2, \"errors\": [], \"items\": [{fails}]}}");
    let passes = "{\"test\": true, \"template\": \"passes\", \"name\": \"passes\", \"line\": 2, \"result\": \"Passed\", \"ran\": true, \"ms\": 1, \"errors\": []}";
    let bravo = format!("{{\"test\": false, \"template\": \"Bravo\", \"name\": \"Bravo\", \"line\": 1, \"ms\": 4, \"errors\": [], \"items\": [{passes}, {odd}]}}");
    format!(
        "\u{feff}[{{\"file\": {bq}, \"executed\": true, \"result\": \"Failed\", \"ms\": 5, \"errors\": [], \"items\": [{bravo}]}}, {{\"file\": {dq}, \"executed\": false, \"result\": \"Failed\", \"ms\": 1, \"errors\": [{{\"message\": \"discovery broke\", \"trace\": {trace_d}, \"lines\": [\"RuntimeException: discovery broke\", {at_d}]}}], \"items\": []}}]"
    )
}

/// With PowerShell installed, only the test files the translator refuses go to PowerShell's own Pester (with the
/// run's settings, quietly); the others run here, and the two make one run: one output in file order, and one results
/// object with the tests in file order.
#[test]
fn only_the_files_it_cant_translate_go_to_powershells_pester() {
    let dir = temp_dir("run-pwsh-files");
    let files = [
        ("A.Tests.ps1", "Describe 'Alpha' { It 'adds' { 1 + 1 | Should -Be 2 } }\n"),
        ("B.Tests.ps1", "Describe 'Bravo' {\n    It 'passes' { }\n    Context 'Odd' {\n        It 'fails' { [System.Net.HttpListener]::new() | Should -BeNullOrEmpty }\n    }\n}\n"),
        ("C.Tests.ps1", "Describe 'Charlie' { It 'passes' { } }\n"),
        ("D.Tests.ps1", "Describe 'Delta' {\n    [System.Net.HttpListener]::new()\n}\n"),
    ];
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let [a, b, c, d] = ["A", "B", "C", "D"].map(|n| crate::value::path_text(&dir.join(format!("{n}.Tests.ps1"))));
    let script = format!(
        "$env:TMPDIR = '{}'\n$c = New-PesterConfiguration\n$c.Run.Path = '.'\n$c.Run.PassThru = $true\n$c.Output.Verbosity = 'Detailed'\n$r = Invoke-Pester -Configuration $c\n\"$($r.Result) $($r.PassedCount) $($r.FailedCount) $($r.TotalCount) $($r.FailedContainersCount)\"\nforeach ($t in $r.Tests) {{ \"$($t.ExpandedPath) | $($t.Result) | $($t.StartLine) | $(@($t.ErrorRecord)[0].ScriptStackTrace)\" }}\nforeach ($k in $r.Containers) {{ \"$($k.Item) $($k.Result) $($k.TotalCount)\" }}\n",
        crate::value::path_text(&dir)
    );
    std::fs::write(dir.join("run.ps1"), script).unwrap();
    let (pb, pd) = (b.clone(), d.clone());
    let (qa, qb, qd) = (crate::json::quote(&a), crate::json::quote(&b), crate::json::quote(&d));
    let system = programs().with("pwsh", move |spawn, _, _, _| {
        let script = &spawn.args[3];
        let config = script.split("-LiteralPath '").nth(1).and_then(|r| r.split('\'').next()).unwrap();
        let result = script.rsplit("-LiteralPath '").next().and_then(|r| r.split('\'').next()).unwrap();
        let given = std::fs::read_to_string(config).unwrap();
        assert!(given.contains(&format!("\"Path\":[{qb},{qd}]")) && !given.contains(&qa) && given.contains("\"Verbosity\":\"None\""), "{given}");
        std::fs::write(result, played_results(&pb, &pd)).unwrap();
        0
    });
    let (mut shell, out, err) = shell_in(&dir, system);
    let code = shell.run_file(&dir.join("run.ps1"), Vec::new());
    let said = |path: &str, line: usize| format!("proxsh: {path} can't be fully converted from PowerShell:\n  line {line}: [System.Net.HttpListener]::new() isn't translated\nproxsh: running it with pwsh instead.\n");
    assert_eq!((err.text(), code), (said(&b, 4) + &said(&d, 2), 0));
    assert_eq!(
        untimed(&out.text()),
        format!(
            "Pester run by Proxy Terminal\n\nRunning tests from 4 files.\n[-] Discovery in {d} failed with:\nRuntimeException: discovery broke\nat <ScriptBlock>, {d}:2\n\nRunning tests from '{a}'\nDescribing Alpha\n  [+] adds T\n\nRunning tests from '{b}'\nDescribing Bravo\n  [+] passes T\n Context Odd\n   [-] fails T\n    Expected $null or empty, but got System.Net.HttpListener.\n    at It 'fails' {{ [System.Net.HttpListener]::new() | Should -BeNullOrEmpty }}, {b}:5\n\nRunning tests from '{c}'\nDescribing Charlie\n  [+] passes T\nTests completed in T\nTests Passed: 3, Failed: 1, Skipped: 0, Inconclusive: 0, NotRun: 0\nContainer failed: 1\n  - {d}\nFailed 3 1 4 1\nAlpha.adds | Passed | 1 | \nBravo.passes | Passed | 2 | \nBravo.Odd.fails | Failed | 5 | at <ScriptBlock>, {b}: line 5\nCharlie.passes | Passed | 1 | \n{a} Passed 1\n{b} Failed 2\n{c} Passed 1\n{d} Failed 0\n"
        )
    );
}

/// A refused file PowerShell's Pester didn't write back (it stopped, or Pester isn't installed) fails as a file whose
/// discovery failed, saying so; the others still run.
#[test]
fn a_refused_file_powershell_didnt_finish_fails_as_a_container() {
    let dir = temp_dir("run-pwsh-unfinished");
    std::fs::write(dir.join("Odd.Tests.ps1"), "Describe 'Odd' { It 'listens' { [System.Net.HttpListener]::new() } }\n").unwrap();
    std::fs::write(dir.join("Fine.Tests.ps1"), "Describe 'Fine' { It 'passes' { } }\n").unwrap();
    let script = format!("$env:TMPDIR = '{}'\n$r = Invoke-Pester -Path . -PassThru -Output None\n\"$($r.Result) $($r.PassedCount) $(@(@($r.Containers)[1].ErrorRecord)[0])\"\n", crate::value::path_text(&dir));
    std::fs::write(dir.join("run.ps1"), script).unwrap();
    let system = programs().with("pwsh", |_, _, _, _| 1);
    let (mut shell, out, _) = shell_in(&dir, system);
    shell.run_file(&dir.join("run.ps1"), Vec::new());
    let odd = crate::value::path_text(&dir.join("Odd.Tests.ps1"));
    assert_eq!(out.text(), format!("Failed 1 can't run {odd} without PowerShell: line 1: [System.Net.HttpListener]::new() isn't translated; PowerShell's Pester didn't finish its run of it\n"));
}

/// A file none of whose tests ran counts no tests in its container, as Pester's containers don't.
#[test]
fn a_file_that_didnt_run_counts_no_tests() {
    let dir = temp_dir("run-container-counts");
    let files = [("A.Tests.ps1", "Describe 'A' { It 'one' { }; It 'two' { } }\n"), ("B.Tests.ps1", "Describe 'B' { It 'three' { } }\n")];
    let script = "$r = Invoke-Pester -Path . -FullName 'B.*' -PassThru -Output None\nforeach ($k in $r.Containers) { \"$($k.Result) $($k.PassedCount) $($k.NotRunCount) $($k.TotalCount)\" }\n";
    let (out, _) = pester(&dir, &files, script);
    assert_eq!(out, "NotRun 0 0 0\nPassed 1 0 1\n");
}

/// Whether a block PowerShell's Pester ran is a Describe or a Context is read from the line it's written on.
#[test]
fn a_read_back_block_is_a_context_when_its_line_says_so() {
    let text: Vec<String> = ["Describe 'a' {", "    Context 'b' {", "    describe 'c' { context 'd' { } }", "    $x = 1"].map(String::from).to_vec();
    assert!(!super::is_context(&text, 1, false));
    assert!(super::is_context(&text, 2, true));
    assert!(!super::is_context(&text, 3, true));
    assert!(super::is_context(&text, 4, true));
    assert!(!super::is_context(&text, 9, false));
}

/// Ctrl+C stops the whole run, not only the test running (as it stops Pester's).
#[test]
fn an_interrupt_stops_the_run() {
    let dir = temp_dir("run-interrupt");
    std::fs::write(dir.join("I.Tests.ps1"), "Describe 'I' {\n    It 'is stopped' { press-ctrl-c; 'still here' }\n    It 'never runs' { $global:ran = $true }\n}\n").unwrap();
    std::fs::write(dir.join("run.ps1"), "Invoke-Pester -Path . -Output None\n\"ran $global:ran\"\n").unwrap();
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let pressed = flag.clone();
    let system = programs().with("press-ctrl-c", move |_, _, _, _| {
        pressed.store(true, std::sync::atomic::Ordering::SeqCst);
        0
    });
    let (mut shell, out, err) = shell_in(&dir, system);
    shell.interrupted = flag;
    let code = shell.run_file(&dir.join("run.ps1"), Vec::new());
    assert_eq!((out.text().as_str(), code), ("", 1), "{}", err.text());
    assert!(err.text().contains("Interrupted"), "{}", err.text());
}

/// A test that threw the text "Interrupted" stopped the whole run as Ctrl+C does, since the run told Ctrl+C by its
/// message: it's only that test's failure.
#[test]
fn a_thrown_interrupted_is_only_its_tests_failure() {
    let dir = temp_dir("run-thrown-interrupted");
    std::fs::write(dir.join("T.Tests.ps1"), "Describe 'T' {\n    It 'throws' { throw 'Interrupted' }\n    It 'runs on' { $global:ran = $true }\n}\n").unwrap();
    std::fs::write(dir.join("run.ps1"), "Invoke-Pester -Path . -Output None\n\"ran $global:ran\"\n").unwrap();
    let (mut shell, out, err) = shell_in(&dir, programs());
    let code = shell.run_file(&dir.join("run.ps1"), Vec::new());
    assert_eq!((out.text().as_str(), code), ("ran True\n", 0), "{}", err.text());
}

/// A setting the runner hasn't, given only as the script runs, stops the run saying so when PowerShell isn't there
/// to run Pester itself.
#[test]
fn a_setting_the_runner_hasnt_is_said_without_powershell() {
    let dir = temp_dir("run-setting");
    let script = "$c = New-PesterConfiguration -Hashtable @{ Run = @{ Path = '.' }; CodeCoverage = @{ Enabled = $true } }\ntry { Invoke-Pester -Configuration $c } catch { \"caught: $_\" }\n";
    let (out, _) = pester(&dir, &[("A.Tests.ps1", "Describe 'A' { It 'a' { } }\n")], script);
    assert_eq!(out, "caught: Invoke-Pester: Pester's CodeCoverage.Enabled isn't followed by Proxy Terminal's runner, and PowerShell isn't installed to run Pester itself\n");
}

/// A test path is a wildcard path, as Pester reads it: `` ` `` keeps the character after it, so a folder named with [ ]
/// is found when given escaped (2026-12-10: the escaped path TestScripts.ps1 gives in such a folder found no tests).
#[test]
fn an_escaped_test_path_names_a_folder_with_brackets() {
    let dir = temp_dir("run-escaped-path");
    std::fs::create_dir_all(dir.join("a [b] c")).unwrap();
    std::fs::write(dir.join("a [b] c/E.Tests.ps1"), "Describe 'E' { It 'runs' { 1 | Should -Be 1 } }\n").unwrap();
    let script = "$path = (Join-Path $PWD 'a [b] c') -replace '([\\[\\]*?`])', '`$1'\n$r = Invoke-Pester -Path $path -PassThru -Output None\n\"$($r.Result) $($r.PassedCount)\"\n";
    let (out, _) = pester(&dir, &[], script);
    assert_eq!(out, "Passed 1\n");
}

/// A path handed to PowerShell has every one of PowerShell's single quotes doubled, the curly ones too, which also end
/// its single-quoted text.
#[test]
fn a_path_handed_to_powershell_doubles_every_single_quote() {
    assert_eq!(super::quote_path(std::path::Path::new("a'b\u{2019}c\u{2018}")), "'a''b\u{2019}\u{2019}c\u{2018}\u{2018}'");
}
