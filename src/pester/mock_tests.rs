//! The tests of Mock and Should -Invoke.

use super::super::tests::{RESULTS, pester};
use crate::testing::temp_dir;

#[test]
fn a_mock_stands_in_for_a_function_while_its_block_or_test_runs() {
    let dir = temp_dir("mock-scope");
    let tests = "BeforeAll {\n    function Get-Name([string]$Who) { \"real $Who\" }\n    function Use-Name([string]$Who) { Get-Name -Who $Who }\n}\nDescribe 'Mocked' {\n    BeforeAll { Mock Get-Name { \"block $Who\" } }\n    It 'uses the block''s' { Use-Name 'a' | Should -Be 'block a' }\n    It 'uses its own' { Mock Get-Name { \"test $Who\" }; Use-Name 'b' | Should -Be 'test b' }\n    It 'is the block''s again' { Use-Name 'c' | Should -Be 'block c' }\n}\nDescribe 'Real' { It 'is real' { Use-Name 'd' | Should -Be 'real d' } }\n";
    let (out, err) = pester(&dir, &[("M.Tests.ps1", tests)], RESULTS);
    assert_eq!(err, "");
    assert_eq!(out, "Mocked.uses the block's | Passed | \nMocked.uses its own | Passed | \nMocked.is the block's again | Passed | \nReal.is real | Passed | \n");
}

#[test]
fn a_mock_with_a_filter_takes_only_the_calls_it_holds_for() {
    let dir = temp_dir("mock-filter");
    let tests = "BeforeAll { function Get-Name([string]$Who) { \"real $Who\" } }\nDescribe 'Filters' {\n    It 'picks by filter' {\n        Mock Get-Name { 'default' }\n        Mock Get-Name { 'for x' } -ParameterFilter { $Who -eq 'x' }\n        Get-Name -Who 'x' | Should -Be 'for x'\n        Get-Name -Who 'y' | Should -Be 'default'\n    }\n    It 'fails a call no filter takes' {\n        Mock Get-Name { 'for x' } -ParameterFilter { $Who -eq 'x' }\n        Get-Name -Who 'y'\n    }\n}\n";
    let (out, _) = pester(&dir, &[("F.Tests.ps1", tests)], RESULTS);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "Filters.picks by filter | Passed | ");
    assert!(lines[1].starts_with("Filters.fails a call no filter takes | Failed | No mock for command 'Get-Name' matched the call: none of the parameter filters matched"), "{out}");
}

#[test]
fn a_program_can_be_mocked() {
    let dir = temp_dir("mock-program");
    let tests = "Describe 'Programs' {\n    It 'mocks git' {\n        Mock git { \"mocked $args\" }\n        git status --short | Should -Be 'mocked status --short'\n        Should -Invoke git -Times 1 -Exactly -ParameterFilter { $args[0] -eq 'status' }\n    }\n    It 'runs git again' { git log | Should -Be 'git log' }\n}\n";
    let (out, _) = pester(&dir, &[("P.Tests.ps1", tests)], RESULTS);
    assert_eq!(out, "Programs.mocks git | Passed | \nPrograms.runs git again | Passed | \n");
}

#[test]
fn should_invoke_counts_the_calls_of_its_test_or_block() {
    let dir = temp_dir("mock-invoke");
    let tests = "BeforeAll { function Get-Name([string]$Who) { $Who } }\nDescribe 'Counts' {\n    BeforeAll { Mock Get-Name { 'm' } }\n    It 'counts its own' {\n        Get-Name 'x'; Get-Name 'y'; Get-Name 'x'\n        Should -Invoke Get-Name -Times 3 -Exactly\n        Should -Invoke Get-Name -Times 2 -Exactly -ParameterFilter { $Who -eq 'x' }\n        Should -Invoke Get-Name 2\n        Should -Not -Invoke Get-Name -ParameterFilter { $Who -eq 'z' }\n    }\n    It 'starts again' { Should -Invoke Get-Name -Times 0 -Exactly }\n    It 'fails short' { Get-Name 'q'; Should -Invoke Get-Name -Times 3 }\n    It 'fails called' { Get-Name 'q'; Should -Not -Invoke Get-Name }\n    It 'fails unmocked' { Should -Invoke Get-Other }\n    AfterAll { Should -Invoke Get-Name -Times 5 -Exactly -Scope Describe }\n}\n";
    // (With the block's failures counted, so the AfterAll's count is checked too: a failing AfterAll passed unseen)
    let script = format!("{RESULTS}\"blocks failed: $($r.FailedBlocksCount)\"\n");
    let (out, _) = pester(&dir, &[("C.Tests.ps1", tests)], &script);
    let file = crate::value::path_text(&dir.join("C.Tests.ps1"));
    assert_eq!(
        out,
        format!(
            "Counts.counts its own | Passed | \nCounts.starts again | Passed | \nCounts.fails short | Failed | Expected Get-Name to be called at least 3 times, but was called 1 time\nPerformed invocations:\n  [*] Get-Name -who 'q' from {file}:12\nCounts.fails called | Failed | Expected Get-Name not to be called, but it was called 1 time\nPerformed invocations:\n  [*] Get-Name -who 'q' from {file}:13\nCounts.fails unmocked | Failed | Should -Invoke: Could not find Mock for command Get-Other\nblocks failed: 0\n"
        )
    );
}

#[test]
fn mock_and_should_invoke_outside_a_run_say_they_are_pesters() {
    let dir = temp_dir("mock-alone");
    std::fs::write(dir.join("m.ps1"), "function F { 1 }\ntry { Mock F { 2 } } catch { \"caught: $_\" }\n").unwrap();
    let (out, _, _) = crate::testing::run(&dir, "./m.ps1");
    assert_eq!(out, "caught: Mock F: mocks are Pester's, made in a test or its set-up while Invoke-Pester runs it\n");
}
