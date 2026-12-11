//! Pester's commands, written as Proxy Terminal's Pester runner's: Describe, Context, It, the set-ups, Should, Mock,
//! New-PesterConfiguration and Invoke-Pester; Import-Module Pester needs nothing. What the runner hasn't is refused by
//! name, so a program running the script uses PowerShell's own Pester.

use super::*;

/// Should's operators the runner has, with Pester's aliases for them, and whether each takes an expected value.
const OPERATORS: &[(&str, &str, bool)] = &[
    ("be", "be", true),
    ("eq", "be", true),
    ("beexactly", "beexactly", true),
    ("ceq", "beexactly", true),
    ("match", "match", true),
    ("matchexactly", "matchexactly", true),
    ("cmatch", "matchexactly", true),
    ("betrue", "betrue", false),
    ("befalse", "befalse", false),
    ("begreaterthan", "begreaterthan", true),
    ("gt", "begreaterthan", true),
    ("belessthan", "belessthan", true),
    ("lt", "belessthan", true),
    ("begreaterorequal", "begreaterorequal", true),
    ("ge", "begreaterorequal", true),
    ("belessorequal", "belessorequal", true),
    ("le", "belessorequal", true),
    ("contain", "contain", true),
    ("bein", "bein", true),
    ("benullorempty", "benullorempty", false),
    ("havecount", "havecount", true),
    ("exist", "exist", false),
    ("throw", "throw", false),
    ("belike", "belike", true),
    ("belikeexactly", "belikeexactly", true),
    ("beoftype", "beoftype", true),
    ("havetype", "beoftype", true),
    ("invoke", "invoke", false),
];

/// Pester's commands the runner hasn't, refused by name.
const NOT_RUN: &[&str] = &[
    "inmodulescope",
    "set-itresult",
    "new-mockobject",
    "assert-mockcalled",
    "assert-verifiablemock",
    "new-pestercontainer",
    "add-shouldoperator",
    "get-shouldoperator",
    "new-fixture",
    "invoke-gherkin",
    "export-nunitreport",
    "export-junitreport",
    "convertto-nunitreport",
    "convertto-junitreport",
    "convertto-pesterresult",
    "get-mockdynamicparameter",
    "set-dynamicparametervariable",
];

/// Pester's configuration settings the runner follows; a script setting another is refused.
const FOLLOWED: &[&str] = &[
    "run.path",
    "run.excludepath",
    "run.passthru",
    "run.skiprun",
    "run.exit",
    "run.throw",
    "filter.fullname",
    "filter.line",
    "output.verbosity",
    "output.stacktraceverbosity",
    "output.ciformat",
    "output.rendermode",
    "testdrive.enabled",
    "testregistry.enabled",
    "debug.showfullerrors",
];

const SECTIONS: &[&str] = &["run", "filter", "codecoverage", "testresult", "should", "debug", "output", "testdrive", "testregistry"];

impl Emitter {
    /// A Pester command as the runner's, or None when this isn't one.
    pub(super) fn pester(&mut self, lower: &str, args: &[Arg], redirects: &str) -> Option<Option<Vec<String>>> {
        let one = |text: String| Some(Some(vec![text]));
        match lower {
            "describe" | "context" => {
                let Some(text) = self.pester_block(lower, args) else { return Some(None) };
                one(format!("{text}{redirects}"))
            }
            "it" => {
                let Some(text) = self.pester_it(args) else { return Some(None) };
                one(format!("{text}{redirects}"))
            }
            "beforeall" | "afterall" | "beforeeach" | "aftereach" | "beforediscovery" => {
                let kind = match lower {
                    "beforeall" => "before-all",
                    "afterall" => "after-all",
                    "beforeeach" => "before-each",
                    "aftereach" => "after-each",
                    _ => "before-discovery",
                };
                let name = pester_name(lower);
                let b = self.bind(name, args, &[p(&["Scriptblock"])], &["Scriptblock"]);
                let Some(Expr::ScriptBlock(block)) = b.get("Scriptblock").cloned() else {
                    self.problem(format!("{name} without a block"));
                    return Some(None);
                };
                let body = self.pester_body(name, &block);
                one(format!("pester-hook {kind} {body}{redirects}"))
            }
            "should" => {
                let Some(text) = self.pester_should(args) else { return Some(None) };
                one(format!("{text}{redirects}"))
            }
            "mock" => {
                let Some(text) = self.pester_mock(args) else { return Some(None) };
                one(format!("{text}{redirects}"))
            }
            "new-pesterconfiguration" => {
                self.pester_configs = true;
                let b = self.bind("New-PesterConfiguration", args, &[p(&["Hashtable"])], &["Hashtable"]);
                let settings = b.get("Hashtable").cloned().map(|h| format!(" {}", self.word(&h))).unwrap_or_default();
                one(format!("pester-config{settings}{redirects}"))
            }
            "invoke-pester" => {
                let Some(text) = self.pester_invoke(args) else { return Some(None) };
                one(format!("{text}{redirects}"))
            }
            // (Pester is the runner's own: importing it, or taking it out, needs nothing)
            "import-module" | "ipmo" | "remove-module" | "rmo" if names_pester(args) => Some(None),
            _ if NOT_RUN.contains(&lower) => {
                self.problem(format!("Pester's {}", pester_name(lower)));
                Some(None)
            }
            _ => None,
        }
    }

    /// A block given to a Pester command: `$_` in it is its -ForEach item. A param() block's names are the item's
    /// keys, which are its variables anyway; one with defaults isn't translated.
    fn pester_body(&mut self, command: &str, block: &Block) -> String {
        let (params, body) = block_params(block);
        if params.iter().any(|p| p.default.is_some() || p.switch) {
            self.problem(format!("a param() block with defaults or switches in {command}"));
        }
        let was = std::mem::replace(&mut self.it, true);
        let catch = std::mem::replace(&mut self.catch, false);
        let in_process = std::mem::replace(&mut self.in_process, false);
        let text = self.braces(&body);
        self.it = was;
        self.catch = catch;
        self.in_process = in_process;
        text
    }

    /// -Skip (or -Skip:$value), taken from the arguments.
    fn pester_skip(&mut self, args: &[Arg]) -> (Vec<Arg>, String) {
        let mut rest = Vec::new();
        let mut skip = String::new();
        for arg in args {
            match arg {
                Arg::Param(name, attached) if name.eq_ignore_ascii_case("skip") => {
                    skip = match attached.as_ref().map(|v| (self.switch_value(v), v)) {
                        None | Some((Some(true), _)) => " --skip (1 == 1)".into(),
                        Some((Some(false), _)) => String::new(),
                        Some((None, v)) => format!(" --skip {}", self.expr(v).arg()),
                    };
                }
                other => rest.push(other.clone()),
            }
        }
        (rest, skip)
    }

    /// Describe or Context: `pester-describe name [--foreach values] [--skip value] {block}`.
    fn pester_block(&mut self, lower: &str, args: &[Arg]) -> Option<String> {
        let name = pester_name(lower);
        let (args, skip) = self.pester_skip(args);
        let b = self.bind(name, &args, &[p(&["Name"]), p(&["Fixture"]), p(&["ForEach"]), p(&["Tag"]), sw(&["AllowNullOrEmptyForEach"])], &["Name", "Fixture"]);
        self.pester_named(name, &b, &skip, &format!("pester-{lower}"), "Fixture")
    }

    /// It: `pester-it name [--foreach values] [--skip value] {block}`.
    fn pester_it(&mut self, args: &[Arg]) -> Option<String> {
        let (args, skip) = self.pester_skip(args);
        if args.iter().any(|a| matches!(a, Arg::Param(n, _) if n.eq_ignore_ascii_case("pending"))) {
            self.problem("Pester's It -Pending");
            return None;
        }
        let b = self.bind("It", &args, &[p(&["Name"]), p(&["Test", "ScriptBlock"]), p(&["ForEach", "TestCases"]), p(&["Tag"]), sw(&["AllowNullOrEmptyForEach"])], &["Name", "Test"]);
        self.pester_named("It", &b, &skip, "pester-it", "Test")
    }

    fn pester_named(&mut self, name: &str, b: &Bound, skip: &str, command: &str, body_key: &str) -> Option<String> {
        let (Some(title), Some(Expr::ScriptBlock(block))) = (b.get("Name").cloned(), b.get(body_key).cloned()) else {
            self.problem(format!("{name} without a name and a block"));
            return None;
        };
        let title = self.word(&title);
        let foreach = b.get("ForEach").cloned().map(|f| format!(" --foreach {}", self.expr(&f).arg())).unwrap_or_default();
        let allow = if b.has("AllowNullOrEmptyForEach") { " --allow-empty" } else { "" };
        let body = self.pester_body(name, &block);
        Some(format!("{command} {title}{foreach}{allow}{skip} {body}"))
    }

    /// Should: `pester-should operator [--not] [--expected value] ...`.
    fn pester_should(&mut self, args: &[Arg]) -> Option<String> {
        let mut op: Option<(&str, bool)> = None;
        let mut negate = false;
        let mut flags: Vec<(&str, String)> = Vec::new();
        let mut positional = Vec::new();
        let mut i = 0;
        let mut expected = None;
        while i < args.len() {
            match &args[i] {
                Arg::Value(v) => positional.push(v.clone()),
                Arg::Param(name, attached) => {
                    let lower = name.to_lowercase();
                    // (A setting's value: after a colon, or the next argument)
                    let mut value = |this: &mut Self| -> Option<Expr> {
                        if let Some(v) = attached {
                            return Some(v.clone());
                        }
                        match args.get(i + 1) {
                            Some(Arg::Value(v)) => {
                                i += 1;
                                Some(v.clone())
                            }
                            _ => {
                                this.problem(format!("Should -{name} without a value"));
                                None
                            }
                        }
                    };
                    if let Some(&(_, canonical, takes)) = OPERATORS.iter().find(|(n, _, _)| *n == lower) {
                        if op.is_some() {
                            self.problem("Should with two operators");
                            return None;
                        }
                        op = Some((canonical, takes));
                        if takes && let (Some(v), _) | (None, Some(Arg::Value(v))) = (attached.clone(), args.get(i + 1).cloned()) {
                            if attached.is_none() {
                                i += 1;
                            }
                            expected = Some(v);
                        }
                    } else {
                        match lower.as_str() {
                            "not" => negate = !matches!(attached.as_ref().map(|v| self.switch_value(v)), Some(Some(false))),
                            "because" => {
                                let v = value(self)?;
                                flags.push(("because", self.word(&v)));
                            }
                            "actualvalue" => {
                                let v = value(self)?;
                                flags.push(("actual", self.expr(&v).arg()));
                            }
                            "expectedvalue" | "expected" | "regularexpression" => expected = Some(value(self)?),
                            "expectedmessage" => {
                                let v = value(self)?;
                                flags.push(("message", self.word(&v)));
                            }
                            "times" => {
                                let v = value(self)?;
                                flags.push(("times", self.expr(&v).arg()));
                            }
                            "exactly" => flags.push(("exactly", String::new())),
                            "parameterfilter" => match value(self)? {
                                Expr::ScriptBlock(block) => {
                                    let body = self.pester_body("Should -Invoke -ParameterFilter", &block);
                                    flags.push(("filter", body));
                                }
                                _ => {
                                    self.problem("Should -ParameterFilter without a block");
                                    return None;
                                }
                            },
                            "scope" => {
                                let v = value(self)?;
                                flags.push(("scope", self.word(&v)));
                            }
                            "commandname" => {
                                let v = value(self)?;
                                flags.push(("command", self.word(&v)));
                            }
                            "literalpath" => flags.push(("literal", String::new())),
                            "erroraction" | "ea" => {
                                let v = value(self)?;
                                if literal_text(&v).is_none_or(|t| !t.eq_ignore_ascii_case("stop")) {
                                    self.problem("Should -ErrorAction other than Stop");
                                    return None;
                                }
                            }
                            _ => {
                                self.problem(format!("Should -{name}"));
                                return None;
                            }
                        }
                    }
                }
            }
            i += 1;
        }
        let Some((op, takes)) = op else {
            // (Pester's old syntax, `Should Be 1`, which Pester itself no longer takes)
            self.problem("Should without an operator after a dash");
            return None;
        };
        let mut positional = positional.into_iter();
        if takes && expected.is_none() {
            expected = positional.next();
        }
        match op {
            "throw" => {
                if let Some(message) = positional.next() {
                    let text = self.word(&message);
                    flags.push(("message", text));
                }
            }
            "invoke" => {
                if let Some(command) = positional.next() {
                    let text = self.word(&command);
                    flags.push(("command", text));
                }
                if let Some(times) = positional.next() {
                    let text = self.expr(&times).arg();
                    flags.push(("times", text));
                }
            }
            _ => {}
        }
        if positional.next().is_some() {
            self.problem(format!("Should -{op} with more values than it takes"));
            return None;
        }
        let mut text = format!("pester-should {op}");
        if negate {
            text.push_str(" --not");
        }
        if let Some(expected) = expected {
            let word = match &expected {
                Expr::Type(ty) => quote(ty),
                other => self.expr(other).arg(),
            };
            text.push_str(&format!(" --expected {word}"));
        }
        for (flag, value) in flags {
            text.push_str(&format!(" --{flag}"));
            if !value.is_empty() {
                text.push_str(&format!(" {value}"));
            }
        }
        Some(text)
    }

    /// Mock: `pester-mock command {block} [--filter {block}]`, for a function or program; a cmdlet the translation
    /// runs as Proxy Terminal's own command can't be mocked.
    fn pester_mock(&mut self, args: &[Arg]) -> Option<String> {
        let b = self.bind("Mock", args, &[p(&["CommandName"]), p(&["MockWith"]), p(&["ParameterFilter"])], &["CommandName", "MockWith"]);
        let Some(command) = b.get("CommandName").and_then(literal_text) else {
            self.problem("Mock of a command named by a value");
            return None;
        };
        let lower = command.to_lowercase();
        if (crate::translate::cmdlets::is_powershells(&lower) || BUILTIN_NAMES.contains(&lower.as_str())) && !self.functions.contains_key(&lower) {
            self.problem(format!("Mock of {command}, which the translation runs as Proxy Terminal's own command"));
            return None;
        }
        let body = match b.get("MockWith").cloned() {
            Some(Expr::ScriptBlock(block)) => format!(" {}", self.pester_body("Mock", &block)),
            Some(_) => {
                self.problem("Mock -MockWith without a block");
                return None;
            }
            None => String::new(),
        };
        let filter = match b.get("ParameterFilter").cloned() {
            Some(Expr::ScriptBlock(block)) => format!(" --filter {}", self.pester_body("Mock -ParameterFilter", &block)),
            Some(_) => {
                self.problem("Mock -ParameterFilter without a block");
                return None;
            }
            None => String::new(),
        };
        Some(format!("pester-mock {}{body}{filter}", quote(&command)))
    }

    /// Invoke-Pester: `pester-invoke [--configuration config] [--path paths] ...`.
    fn pester_invoke(&mut self, args: &[Arg]) -> Option<String> {
        self.pester_configs = true;
        let b = self.bind(
            "Invoke-Pester",
            args,
            &[p(&["Path", "Script"]), p(&["ExcludePath"]), p(&["FullNameFilter"]), p(&["Output"]), sw(&["PassThru"]), p(&["Configuration"])],
            &["Path"],
        );
        if let Some(output) = b.get("Output").and_then(literal_text)
            && !["none", "normal", "detailed"].contains(&output.to_lowercase().as_str())
        {
            self.problem(format!("Invoke-Pester -Output {output}"));
            return None;
        }
        let mut text = String::from("pester-invoke");
        for (key, flag) in [("Configuration", "configuration"), ("Path", "path"), ("ExcludePath", "exclude-path"), ("FullNameFilter", "full-name"), ("Output", "output")] {
            if let Some(value) = b.get(key).cloned() {
                text.push_str(&format!(" --{flag} {}", self.expr(&value).arg()));
            }
        }
        if b.has("PassThru") {
            text.push_str(" --passthru");
        }
        Some(text)
    }

    /// A Pester configuration's setting being set that the runner doesn't follow, in a script that makes one: what to
    /// refuse it as.
    pub(super) fn pester_setting(&self, target: &Expr) -> Option<String> {
        if !self.pester_configs {
            return None;
        }
        let mut names = Vec::new();
        let mut at = target;
        while let Expr::Member(inner, name) = at {
            names.push(name.to_lowercase());
            at = inner;
        }
        if !matches!(at, Expr::Var(_)) || names.len() < 2 {
            return None;
        }
        names.reverse();
        if !SECTIONS.contains(&names[0].as_str()) {
            return None;
        }
        let setting = format!("{}.{}", names[0], names[1]);
        if names.len() > 2 {
            return Some(format!("Pester's configuration {setting} set through .{}", names[2..].join(".")));
        }
        (!FOLLOWED.contains(&setting.as_str())).then(|| format!("Pester's configuration {setting}"))
    }
}

/// Pester's name for a command written in small letters.
fn pester_name(lower: &str) -> &'static str {
    match lower {
        "describe" => "Describe",
        "context" => "Context",
        "beforeall" => "BeforeAll",
        "afterall" => "AfterAll",
        "beforeeach" => "BeforeEach",
        "aftereach" => "AfterEach",
        "beforediscovery" => "BeforeDiscovery",
        "inmodulescope" => "InModuleScope",
        "set-itresult" => "Set-ItResult",
        "new-mockobject" => "New-MockObject",
        "assert-mockcalled" => "Assert-MockCalled",
        "assert-verifiablemock" => "Assert-VerifiableMock",
        "new-pestercontainer" => "New-PesterContainer",
        "add-shouldoperator" => "Add-ShouldOperator",
        "get-shouldoperator" => "Get-ShouldOperator",
        "new-fixture" => "New-Fixture",
        "invoke-gherkin" => "Invoke-Gherkin",
        "export-nunitreport" => "Export-NUnitReport",
        "export-junitreport" => "Export-JUnitReport",
        "convertto-nunitreport" => "ConvertTo-NUnitReport",
        "convertto-junitreport" => "ConvertTo-JUnitReport",
        "convertto-pesterresult" => "ConvertTo-PesterResult",
        "get-mockdynamicparameter" => "Get-MockDynamicParameter",
        _ => "Set-DynamicParameterVariable",
    }
}

/// Whether Import-Module (or Remove-Module) names Pester.
fn names_pester(args: &[Arg]) -> bool {
    let mut i = 0;
    while i < args.len() {
        match &args[i] {
            Arg::Param(name, attached) if name.eq_ignore_ascii_case("name") => {
                let value = attached.clone().or_else(|| match args.get(i + 1) {
                    Some(Arg::Value(v)) => Some(v.clone()),
                    _ => None,
                });
                return value.as_ref().and_then(literal_text).is_some_and(|t| t.eq_ignore_ascii_case("pester"));
            }
            Arg::Param(_, None) => {
                // (A parameter's value follows unless it's a switch)
                let lower = if let Arg::Param(name, _) = &args[i] { name.to_lowercase() } else { String::new() };
                if !["force", "global", "passthru", "disablenamechecking", "noclobber", "asjob", "verbose", "debug"].contains(&lower.as_str()) {
                    i += 1;
                }
            }
            Arg::Param(..) => {}
            Arg::Value(v) => return literal_text(v).is_some_and(|t| t.eq_ignore_ascii_case("pester")),
        }
        i += 1;
    }
    false
}
