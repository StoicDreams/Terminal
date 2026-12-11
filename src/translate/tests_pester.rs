//! What Pester's commands become with the runner built in, what of them is refused, and that without it they're all
//! refused by name, so a program runs PowerShell's own Pester.

#[cfg(feature = "pester")]
use super::tests::{refuses, translates};

#[cfg(feature = "pester")]
#[test]
fn pesters_blocks_tests_and_set_ups_are_the_runners() {
    translates(&[
        ("Describe 'D' { It 'x' { 1 | Should -Be 1 } }", "pester-describe \"D\" {\n    pester-it \"x\" {\n        1 | pester-should be --expected (1)\n    }\n}\n"),
        ("Context 'C' -Tag fast { }", "pester-context \"C\" { }\n"),
        ("Describe 'D <_>' -ForEach $kinds { }", "pester-describe \"D <_>\" --foreach $kinds { }\n"),
        ("It 'x <a>' -TestCases @(@{ a = 1 }) { $a }", "pester-it \"x <a>\" --foreach ({a: 1} | list) {\n    $a\n}\n"),
        ("It 'x' -ForEach @() -AllowNullOrEmptyForEach { }", "pester-it \"x\" --foreach ([]) --allow-empty { }\n"),
        ("It 'x' -Skip { }", "pester-it \"x\" --skip (1 == 1) { }\n"),
        ("It 'x' -Skip:$IsWindows { }", "pester-it \"x\" --skip ($os == \"windows\") { }\n"),
        ("It 'x' -Skip:$false { }", "pester-it \"x\" { }\n"),
        ("It 'x' { param($a) $a }", "pester-it \"x\" {\n    $a\n}\n"),
        ("It 'x' { $_ }", "pester-it \"x\" {\n    $it\n}\n"),
        ("BeforeAll { $x = 1 }", "pester-hook before-all {\n    let x = 1\n}\n"),
        ("AfterAll { }\nBeforeEach { }\nAfterEach { }\nBeforeDiscovery { }", "pester-hook after-all { }\npester-hook before-each { }\npester-hook after-each { }\npester-hook before-discovery { }\n"),
    ]);
}

#[cfg(feature = "pester")]
#[test]
fn should_and_its_operators_are_the_runners() {
    translates(&[
        ("$x | Should -Be 1 -Because 'why'", "$x | pester-should be --expected (1) --because \"why\"\n"),
        ("$x | Should -Not -BeExactly 'a'", "$x | pester-should beexactly --not --expected \"a\"\n"),
        ("$x | Should -MatchExactly (Text 'a')", "$x | pester-should matchexactly --expected (Text \"a\")\n"),
        ("$true | Should -BeTrue", "(1 == 1) | pester-should betrue\n"),
        ("$x | Should -BeOfType [int]", "$x | pester-should beoftype --expected \"[int]\"\n"),
        ("$x | Should -HaveCount 2", "$x | pester-should havecount --expected (2)\n"),
        ("$x | Should -EQ 2", "$x | pester-should be --expected (2)\n"),
        ("$x | Should -Be:5", "$x | pester-should be --expected (5)\n"),
        ("Should -ActualValue $x -BeNullOrEmpty", "pester-should benullorempty --actual $x\n"),
        ("{ throw 'x' } | Should -Throw 'x*'", "({\n    throw \"x\"\n}) | pester-should throw --message \"x*\"\n"),
        ("{ } | Should -Throw -ExpectedMessage 'm'", "({ }) | pester-should throw --message \"m\"\n"),
        ("Should -Invoke Get-Name 2 -Exactly -ParameterFilter { $Who -eq 'x' } -Scope Describe", "pester-should invoke --exactly --filter {\n    $who eqi \"x\"\n} --scope Describe --command Get-Name --times (2)\n"),
        ("Should -Not -Invoke -CommandName git", "pester-should invoke --not --command git\n"),
        ("$x | Should -Exist -ErrorAction Stop", "$x | pester-should exist\n"),
    ]);
    refuses(&[
        ("$x | Should Be 1", "line 1: Should without an operator after a dash isn't translated"),
        ("$x | Should -HaveParameter Name", "line 1: Should -HaveParameter isn't translated"),
        ("{ } | Should -Throw -ExceptionType ([ArgumentException])", "line 1: Should -ExceptionType isn't translated"),
        ("{ } | Should -Throw -ErrorId 'x'", "line 1: Should -ErrorId isn't translated"),
        ("$x | Should -Be 1 -ErrorAction Continue", "line 1: Should -ErrorAction other than Stop isn't translated"),
        ("$x | Should -Be 1 -BeTrue", "line 1: Should with two operators isn't translated"),
        ("$x | Should -FileContentMatch 'a'", "line 1: Should -FileContentMatch isn't translated"),
        ("Should -InvokeVerifiable", "line 1: Should -InvokeVerifiable isn't translated"),
    ]);
}

#[cfg(feature = "pester")]
#[test]
fn mocks_of_functions_and_programs_are_the_runners_and_of_cmdlets_refused() {
    translates(&[
        ("function Get-Name { }\nMock Get-Name { 'm' } -ParameterFilter { $Who -eq 'x' }", "fn Get-Name() { }\npester-mock \"Get-Name\" {\n    \"m\"\n} --filter {\n    $who eqi \"x\"\n}\n"),
        ("Mock git", "pester-mock \"git\"\n"),
    ]);
    refuses(&[
        ("Mock Start-Process { }", "line 1: Mock of Start-Process, which the translation runs as Proxy Terminal's own command isn't translated"),
        ("Mock ls { }", "line 1: Mock of ls, which the translation runs as Proxy Terminal's own command isn't translated"),
        ("Mock $name { }", "line 1: Mock of a command named by a value isn't translated"),
        ("Mock git { } -ModuleName Tools", "line 1: Mock's -ModuleName isn't translated"),
        ("Mock git { } -Verifiable", "line 1: Mock's -Verifiable isn't translated"),
        ("InModuleScope Tools { }", "line 1: Pester's InModuleScope isn't translated"),
        ("Set-ItResult -Skipped", "line 1: Pester's Set-ItResult isn't translated"),
        ("Assert-MockCalled git", "line 1: Pester's Assert-MockCalled isn't translated"),
        ("New-PesterContainer -Path x", "line 1: Pester's New-PesterContainer isn't translated"),
        ("It 'x' -Pending { }", "line 1: Pester's It -Pending isn't translated"),
        ("It 'x' { param($a = 1) }", "line 1: a param() block with defaults or switches in It isn't translated"),
        ("It 'x' {\n    Set-Content TestDrive:\\a.txt 'x'\n}", "line 2: Pester's TestDrive: drive (`$TestDrive` is its folder) isn't translated"),
    ]);
}

#[cfg(feature = "pester")]
#[test]
fn pesters_module_configuration_and_runs_are_the_runners() {
    translates(&[
        ("Import-Module Pester", ""),
        ("Import-Module -Name Pester -MinimumVersion $minimum -Force", ""),
        ("Remove-Module Pester", ""),
        ("$c = New-PesterConfiguration", "let c = pester-config\n"),
        ("$c = New-PesterConfiguration -Hashtable @{ Run = @{ Path = '.' } }", "let c = pester-config ({Run: {Path: \".\"}})\n"),
        (
            "$c = New-PesterConfiguration\n$c.Run.Path = 'tests'\n$c.Run.PassThru = $true\n$c.Filter.FullName = $Name\n$c.Filter.Line = 'a:1'\n$c.Output.Verbosity = 'Detailed'\n$r = Invoke-Pester -Configuration $c\n$r.Result",
            "let c = pester-config\nlet c.Run.Path = \"tests\"\nlet c.Run.PassThru = true\nlet c.Filter.path = $name\nlet c.Filter.Line = \"a:1\"\nlet c.Output.Verbosity = \"Detailed\"\nlet r = pester-invoke --configuration $c\n(task-result $r)\n",
        ),
        ("Invoke-Pester", "pester-invoke\n"),
        ("Invoke-Pester -Path tests -Output Detailed -PassThru", "pester-invoke --path \"tests\" --output \"Detailed\" --passthru\n"),
        ("Invoke-Pester ./a.Tests.ps1 -FullNameFilter '*x*' -ExcludePath b", "pester-invoke --path \"./a.Tests.ps1\" --exclude-path \"b\" --full-name \"*x*\"\n"),
    ]);
    refuses(&[
        ("$c = New-PesterConfiguration\n$c.CodeCoverage.Enabled = $true", "line 2: Pester's configuration codecoverage.enabled isn't translated"),
        ("$c = New-PesterConfiguration\n$c.TestResult.OutputPath = 'x'", "line 2: Pester's configuration testresult.outputpath isn't translated"),
        ("$c = New-PesterConfiguration\n$c.Filter.Tag = 'fast'", "line 2: Pester's configuration filter.tag isn't translated"),
        ("$c = New-PesterConfiguration\n$c.Run.Path.Value = 'x'", "line 2: Pester's configuration run.path set through .value isn't translated"),
        ("Invoke-Pester -CI", "line 1: Invoke-Pester's -CI isn't translated"),
        ("Invoke-Pester -TagFilter fast", "line 1: Invoke-Pester's -TagFilter isn't translated"),
        ("Invoke-Pester -Output Diagnostic", "line 1: Invoke-Pester -Output Diagnostic isn't translated"),
    ]);
    // (A script making no Pester configuration sets such names as it likes)
    translates(&[("$o.CodeCoverage.Enabled = $true", "let o.CodeCoverage.Enabled = true\n")]);
}

/// Without the runner, Pester's commands are refused by name, as before it, so a program uses PowerShell's Pester.
#[cfg(not(feature = "pester"))]
#[test]
fn without_the_runner_pesters_commands_are_refused() {
    use super::tests::refuses;
    refuses(&[
        ("Import-Module Pester", "line 1: Import-Module Pester, a module of PowerShell's own isn't translated"),
        ("$c = New-PesterConfiguration", "line 1: the cmdlet New-PesterConfiguration isn't translated"),
        ("Invoke-Pester -Configuration $c", "line 1: the cmdlet Invoke-Pester isn't translated"),
        ("Describe 'D' { }", "line 1: the cmdlet Describe isn't translated"),
        ("It 'x' { }", "line 1: the cmdlet It isn't translated"),
        ("BeforeAll { }", "line 1: the cmdlet BeforeAll isn't translated"),
        ("BeforeDiscovery { }", "line 1: the cmdlet BeforeDiscovery isn't translated"),
        ("InModuleScope Tools { }", "line 1: the cmdlet InModuleScope isn't translated"),
        ("$x | Should -Be 1", "line 1: the cmdlet Should isn't translated"),
        ("Mock git { }", "line 1: the cmdlet Mock isn't translated"),
    ]);
}
