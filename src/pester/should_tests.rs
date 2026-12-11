//! The tests of Should: each operator passing and failing, with Pester's messages.

use super::super::tests::{RESULTS, pester};
use crate::testing::temp_dir;

/// Runs one test per line of `tests` (`name { body }`), giving each test's `result | message`.
fn outcomes(name: &str, tests: &[(&str, &str)]) -> Vec<String> {
    let dir = temp_dir(name);
    let body: String = tests.iter().map(|(n, b)| format!("    It '{n}' {{ {b} }}\n")).collect();
    let (out, err) = pester(&dir, &[("S.Tests.ps1", &format!("Describe 'S' {{\n{body}}}\n"))], RESULTS);
    assert_eq!(err, "");
    let mut found = Vec::new();
    let mut lines = out.lines().peekable();
    while let Some(line) = lines.next() {
        let mut text = line.split_once(" | ").map(|(_, rest)| rest.to_string()).unwrap_or_default();
        // (A message of many lines goes on until the next test's)
        while lines.peek().is_some_and(|l| !l.starts_with("S.")) {
            text.push('\n');
            text.push_str(lines.next().unwrap());
        }
        found.push(text);
    }
    found
}

#[test]
fn operators_that_pass_pass() {
    let tests = [
        ("be", "1 | Should -Be 1; 'ABC' | Should -Be 'abc'; '1' | Should -Be 1; @(1, 2) | Should -Be @(1, 2); $null | Should -Be $null; @() | Should -Be $null"),
        ("not be", "1 | Should -Not -Be 2"),
        ("be exactly", "'abc' | Should -BeExactly 'abc'; 'ABC' | Should -Not -BeExactly 'abc'"),
        ("match", "'abc' | Should -Match 'B'; 'abc' | Should -MatchExactly 'b'; 'abc' | Should -Not -MatchExactly 'B'"),
        ("truth", "1 | Should -BeTrue; 0 | Should -BeFalse; $null | Should -BeFalse; @(1, 2) | Should -BeTrue"),
        ("order", "2 | Should -BeGreaterThan 1; 1 | Should -BeLessThan 2; 2 | Should -BeGreaterOrEqual 2; 2 | Should -BeLessOrEqual 2; 1 | Should -Not -BeGreaterThan 1"),
        ("collections", "@('a', 'b') | Should -Contain 'A'; 'a' | Should -BeIn @('a', 'b'); @(1, 2) | Should -HaveCount 2; @() | Should -HaveCount 0; @(1) | Should -Not -HaveCount 2"),
        ("empty", "$null | Should -BeNullOrEmpty; '' | Should -BeNullOrEmpty; @() | Should -BeNullOrEmpty; @{} | Should -BeNullOrEmpty; 'x' | Should -Not -BeNullOrEmpty"),
        ("like", "'abc' | Should -BeLike 'A*'; 'abc' | Should -BeLikeExactly 'a*'; 'abc' | Should -Not -BeLikeExactly 'A*'"),
        ("type", "'abc' | Should -BeOfType [string]; 1 | Should -BeOfType [int]; @{} | Should -BeOfType [hashtable]; 1 | Should -Not -BeOfType [string]"),
        ("exist", "$PSScriptRoot | Should -Exist; (Join-Path $PSScriptRoot 'nothing') | Should -Not -Exist"),
        ("throw", "{ throw 'boom' } | Should -Throw; { throw 'boom here' } | Should -Throw 'boom*'; { throw 'x' } | Should -Throw -ExpectedMessage 'x'; { 1 } | Should -Not -Throw; { Get-NothingAtAll } | Should -Throw"),
        ("actual value", "Should -ActualValue 3 -Be 3; Should -ActualValue @(1, 2) -HaveCount 2"),
        ("each item", "@(2, 3) | Should -BeGreaterThan 1"),
    ];
    let found = outcomes("should-pass", &tests);
    assert_eq!(found.len(), tests.len());
    for (outcome, (name, _)) in found.iter().zip(&tests) {
        assert_eq!(outcome, "Passed | ", "{name}");
    }
}

/// Each operator failing says so as Pester 5 and later do (the messages read from real Pester's).
#[test]
fn operators_that_fail_say_why_as_pester_does() {
    let tests = [
        ("1 | Should -Be 2 -Because 'one is not two'", "Expected 2, because one is not two, but got 1."),
        ("5 | Should -Not -Be 5", "Expected 5 to be different from the actual value, but got the same value."),
        ("$null | Should -Be 'x'", "Expected 'x', but got $null."),
        ("$true | Should -Be $false", "Expected $false, but got $true."),
        ("@(1, 2) | Should -Be @(1, 2, 3)", "Expected a collection @(1, 2, 3) with length 3, but got a collection @(1, 2) with length 2."),
        ("@(1, 2, 3) | Should -Be @(1, 5, 3)", "Expected collections to be the same, but they were different.\nCollection lengths are both 3.\nCollections differ at index 1.\nExpected: @(1, 5, 3)\nBut was:  @(1, 2, 3)"),
        ("'hello world' | Should -Be 'hello there'", "Expected strings to be the same, but they were different.\nString lengths are both 11.\nStrings differ at index 6.\nExpected: 'hello there'\nBut was:  'hello world'\n           ------^"),
        ("'abc' | Should -Be 'abcd'", "Expected strings to be the same, but they were different.\nExpected length: 4\nActual length:   3\nStrings differ at index 3.\nExpected: 'abcd'\nBut was:  'abc'\n           ---^"),
        ("\"a`nb\" | Should -Be \"a`nc\"", "Expected strings to be the same, but they were different.\nString lengths are both 3.\nStrings differ at index 2.\nExpected: 'a\u{240a}c'\nBut was:  'a\u{240a}b'\n           --^"),
        ("'ABC' | Should -BeExactly 'abc'", "Expected strings to be the same, but they were different.\nString lengths are both 3.\nStrings differ at index 0.\nExpected: 'abc'\nBut was:  'ABC'\n           ^"),
        ("'abc' | Should -Match 'x'", "Expected regular expression 'x' to match 'abc', but it did not match."),
        ("'abc' | Should -Not -Match 'b'", "Expected regular expression 'b' to not match 'abc', but it did match."),
        ("'abc' | Should -MatchExactly 'B'", "Expected regular expression 'B' to case sensitively match 'abc', but it did not match."),
        ("'abc' | Should -Not -MatchExactly 'b'", "Expected regular expression 'b' to not case sensitively match 'abc', but it did match."),
        ("0 | Should -BeTrue", "Expected $true, but got 0."),
        ("'x' | Should -BeFalse -Because 'reasons'", "Expected $false, because reasons, but got 'x'."),
        ("1 | Should -BeGreaterThan 2", "Expected the actual value to be greater than 2, but got 1."),
        ("3 | Should -BeLessThan 2", "Expected the actual value to be less than 2, but got 3."),
        ("@(1, 2, 3) | Should -BeGreaterThan 2", "Expected the actual value to be greater than 2, but got 1."),
        ("@('a', 'b') | Should -Contain 'c'", "Expected 'c' to be found in collection @('a', 'b'), but it was not found."),
        ("@('a', 'b') | Should -Not -Contain 'a'", "Expected 'a' to not be found in collection @('a', 'b'), but it was found."),
        ("'x' | Should -BeNullOrEmpty", "Expected $null or empty, but got 'x'."),
        ("@() | Should -Not -BeNullOrEmpty", "Expected a value, but got $null or empty."),
        ("@(1, 2) | Should -HaveCount 3", "Expected a collection with size 3, but got collection with size 2 @(1, 2)."),
        ("'/nope/missing' | Should -Exist", "Expected path '/nope/missing' to exist, but it did not exist."),
        ("{ 1 } | Should -Throw", "Expected an exception to be thrown, but no exception was thrown."),
        ("{ throw 'boom' } | Should -Throw 'bang'", "Expected an exception with message like 'bang' to be thrown, but the message was 'boom'."),
        ("{ throw 'boom' } | Should -Not -Throw", "Expected no exception to be thrown, but an exception \"boom\" was thrown."),
        ("'abc' | Should -BeLike 'x*'", "Expected like wildcard 'x*' to match 'abc', but it did not match."),
        ("'abc' | Should -BeOfType [int]", "Expected the value to have type [int] or any of its subtypes, but got 'abc' with type [string]."),
        ("@() | Should -Be 1", "Expected 1, but got $null."),
        ("@() | Should -Match 'a'", "Expected regular expression 'a' to match $null, but it did not match."),
        ("'b' | Should -BeIn @('a')", "Expected collection a to contain 'b', but it was not found."),
    ];
    let named: Vec<(String, &str)> = tests.iter().enumerate().map(|(i, (body, _))| (format!("t{i}"), *body)).collect();
    let found = outcomes("should-fail", &named.iter().map(|(n, b)| (n.as_str(), *b)).collect::<Vec<_>>());
    assert_eq!(found.len(), tests.len());
    for (outcome, (body, message)) in found.iter().zip(&tests) {
        assert_eq!(outcome, &format!("Failed | {message}"), "{body}");
    }
}

#[test]
fn a_failing_should_stops_its_test_and_names_its_line() {
    let dir = temp_dir("should-line");
    let tests = "Describe 'S' {\n    It 'stops' {\n        1 | Should -Be 2\n        throw 'never here'\n    }\n}\n";
    let script = "$c = New-PesterConfiguration\n$c.Run.Path = '.'\n$c.Output.Verbosity = 'Detailed'\nInvoke-Pester -Configuration $c\n";
    let (out, _) = pester(&dir, &[("S.Tests.ps1", tests)], script);
    let file = crate::value::path_text(&dir.join("S.Tests.ps1"));
    assert!(out.contains(&format!("  [-] stops T\n   Expected 2, but got 1.\n   at 1 | Should -Be 2, {file}:3\n")), "{out}");
}

#[test]
fn should_outside_a_run_stops_the_script_with_its_message() {
    let dir = temp_dir("should-alone");
    std::fs::write(dir.join("s.ps1"), "try { 1 | Should -Be 2 } catch { \"caught: $_\" }\n'after'\n").unwrap();
    let (out, err, _) = crate::testing::run(&dir, "./s.ps1");
    assert_eq!((out.as_str(), err.as_str()), ("caught: Expected 2, but got 1.\nafter\n", ""));
}

/// A hashtable is Should -Be (and -Contain) only to itself, as Pester compares them, and a hashtable expected is a
/// collection of itself in the message.
#[test]
fn a_hashtable_is_the_same_only_as_itself() {
    let tests = [
        ("same", "$h = @{ a = 1 }; $h | Should -Be $h; @($h) | Should -Contain $h"),
        ("be", "@{ a = 1 } | Should -Be @{ a = 1 }"),
        ("scalar", "5 | Should -Be @{ a = 1 }"),
        ("contain", "@(@{ a = 1 }) | Should -Contain @{ a = 1 }"),
    ];
    let found = outcomes("should-hashtables", &tests);
    assert_eq!(
        found,
        [
            "Passed | ".to_string(),
            "Failed | Expected collections to be the same, but they were different.\nCollection lengths are both 1.\nCollections differ at index 0.\nExpected: @(System.Collections.Hashtable)\nBut was:  @(System.Collections.Hashtable)".into(),
            "Failed | Expected collections to be the same, but they were different.\nCollection lengths are both 1.\nCollections differ at index 0.\nExpected: @(System.Collections.Hashtable)\nBut was:  5".into(),
            "Failed | Expected System.Collections.Hashtable to be found in collection @(System.Collections.Hashtable), but it was not found.".into(),
        ]
    );
}
