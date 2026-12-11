//! The tests of the Pester runner's discovery: blocks, tests, their names and set-ups.

use crate::testing::{run, temp_dir};
use std::path::Path;

/// Writes the files and runs `script` (PowerShell) in the folder, giving its output with times as "T", and its errors.
pub(super) fn pester(dir: &Path, files: &[(&str, &str)], script: &str) -> (String, String) {
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::write(dir.join("run.ps1"), script).unwrap();
    let (out, err, _) = run(dir, "./run.ps1");
    (untimed(&out), err)
}

/// Text with the times Pester writes (`5ms`, `1.25s`) as "T".
pub(super) fn untimed(text: &str) -> String {
    let regex = crate::regex::Regex::new(r"\b\d+(\.\d+)?m?s\b").unwrap();
    let lines: Vec<String> = text.lines().map(|l| regex.replace_all(l, "T").unwrap_or_else(|_| l.to_string())).collect();
    lines.join("\n") + if text.ends_with('\n') { "\n" } else { "" }
}

/// A run of the folder's test files, writing each test's `path | result | message`.
pub(super) const RESULTS: &str = "$c = New-PesterConfiguration\n$c.Run.Path = '.'\n$c.Run.PassThru = $true\n$c.Output.Verbosity = 'None'\n$r = Invoke-Pester -Configuration $c\nforeach ($t in $r.Tests) { \"$($t.ExpandedPath) | $($t.Result) | $($t.ErrorRecord[0])\" }\n";

#[test]
fn names_fill_in_their_items_keys_and_variables() {
    use crate::value::{Map, Value};
    let (shell, _, _) = crate::testing::shell_in(&temp_dir("pester-names"), crate::testing::programs());
    let mut inner = Map::table();
    inner.insert("Deep", Value::Int(3));
    let mut item = Map::table();
    item.insert("Name", Value::Str("one".into()));
    item.insert("Inner", Value::Map(inner));
    let item = Value::Map(item);
    assert_eq!(super::expand(&shell, "<name> is <Inner.Deep>, <missing>!", Some(&item)), "one is 3, !");
    assert_eq!(super::expand(&shell, "<_>", Some(&Value::Str("x".into()))), "x");
    assert_eq!(super::expand(&shell, "a < b and <c d>", None), "a < b and <c d>");
    assert_eq!(super::expand(&shell, "<_>", Some(&item)), "System.Collections.Hashtable");
}

#[test]
fn foreach_makes_a_block_or_test_for_each_item_with_its_keys_as_variables() {
    let dir = temp_dir("pester-foreach");
    let tests = "BeforeDiscovery { $kinds = @('a', 'b') }\nDescribe 'Kind <_>' -ForEach $kinds {\n    It 'is <_>' { $_ | Should -BeIn @('a', 'b') }\n    It 'adds <x> and <y>' -TestCases @(@{ x = 1; y = 2 }, @{ x = 2; y = 2 }) { $x + $y | Should -Be 3 }\n}\n";
    let (out, err) = pester(&dir, &[("tests/K.Tests.ps1", tests)], RESULTS);
    assert_eq!(err, "");
    assert_eq!(
        out,
        "Kind a.is a | Passed | \nKind a.adds 1 and 2 | Passed | \nKind a.adds 2 and 2 | Failed | Expected 3, but got 4.\nKind b.is b | Passed | \nKind b.adds 1 and 2 | Passed | \nKind b.adds 2 and 2 | Failed | Expected 3, but got 4.\n"
    );
}

#[test]
fn an_empty_or_null_foreach_fails_discovery_unless_allowed() {
    let dir = temp_dir("pester-empty");
    let script = "$c = New-PesterConfiguration\n$c.Run.Path = '.'\n$c.Run.PassThru = $true\n$c.Output.Verbosity = 'None'\n$r = Invoke-Pester -Configuration $c\nforeach ($k in $r.Containers) { \"$(Split-Path $k.Item -Leaf) $($k.Result) $(@($k.ErrorRecord)[0])\" }\n\"$($r.TotalCount)\"\n";
    let files = [
        ("Empty.Tests.ps1", "Describe 'D' { It 'none <_>' -ForEach @() { } }\n"),
        ("Null.Tests.ps1", "Describe 'D' { It 'none <_>' -ForEach $nothing { } }\n"),
        ("Allowed.Tests.ps1", "Describe 'D' { It 'none <_>' -ForEach @() -AllowNullOrEmptyForEach { }; It 'one' { } }\n"),
    ];
    let (out, _) = pester(&dir, &files, script);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "Allowed.Tests.ps1 Passed ");
    assert_eq!(lines[1], "Empty.Tests.ps1 Failed It 'none <_>' was given an empty array for -ForEach. If an empty array is expected, use -AllowNullOrEmptyForEach on this It.");
    assert!(lines[2].starts_with("Null.Tests.ps1 Failed It 'none <_>' was given $null for -ForEach. If the data comes from a variable"), "{}", lines[2]);
    assert_eq!(lines[3], "1");
}

#[test]
fn set_ups_and_tests_outside_discovery_say_where_pester_has_them() {
    let dir = temp_dir("pester-misplaced");
    let tests = "Describe 'D' {\n    It 'nests' { It 'inner' { } }\n    It 'hooks' { BeforeAll { } }\n    It 'describes' { Describe 'x' { } }\n}\n";
    let (out, _) = pester(&dir, &[("M.Tests.ps1", tests)], RESULTS);
    assert_eq!(
        out,
        "D.nests | Failed | It 'inner' is inside a test or a set-up, where Pester can't have one\nD.hooks | Failed | BeforeAll is inside a test or a set-up, where Pester can't have one\nD.describes | Failed | Describe 'x' is inside a test or a set-up, where Pester can't have one\n"
    );
}

#[test]
fn a_test_file_run_on_its_own_runs_its_tests_and_nothing_after() {
    let dir = temp_dir("pester-alone");
    std::fs::write(dir.join("Alone.Tests.ps1"), "Describe 'Alone' { It 'passes' { 1 | Should -Be 1 }; It 'fails' { 1 | Should -Be 2 } }\n'after the tests'\n").unwrap();
    let (out, _, code) = run(&dir, "./Alone.Tests.ps1");
    let out = untimed(&out);
    assert!(out.contains("[-] Alone.fails T\n Expected 2, but got 1.\n"), "{out}");
    assert!(out.contains("Tests Passed: 1, Failed: 1, Skipped: 0, Inconclusive: 0, NotRun: 0\n"), "{out}");
    assert!(!out.contains("after the tests"), "{out}");
    assert_eq!(code, 0);
}

#[test]
fn pester_is_listed_as_a_module_and_importing_it_needs_nothing() {
    let dir = temp_dir("pester-module");
    let script = "Import-Module -Name Pester -MinimumVersion ([version]'5.5.0') -Force\n$found = Get-Module -ListAvailable -Name Pester | Where-Object Version -GE ([version]'5.5.0')\n\"$(@($found).Count) $($found.Name)\"\n(Get-Module Pester).Name\nRemove-Module Pester\n";
    std::fs::write(dir.join("m.ps1"), script).unwrap();
    let (out, err, _) = run(&dir, "./m.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("1 Pester\nPester\n", ""));
}
