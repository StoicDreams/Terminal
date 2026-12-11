//! Pester's tests run by Proxy Terminal itself, so a project's `*.Tests.ps1` files run without PowerShell installed.
//!
//! The translator writes Pester's commands as the built-in commands here: Describe and Context as `pester-describe`
//! and `pester-context`, It as `pester-it`, BeforeAll and the other set-ups as `pester-hook`, Should as
//! `pester-should`, Mock as `pester-mock`, New-PesterConfiguration as `pester-config` and Invoke-Pester as
//! `pester-invoke`. As Pester 5 and later do, Invoke-Pester runs each test file twice over: discovery runs the file,
//! and its Describe and Context blocks' bodies, to find the tests (BeforeDiscovery's code runs then too); the run then
//! runs each block's BeforeAll, each test with its BeforeEach and AfterEach, and the block's AfterAll, each block
//! and test in a scope of its own, so what one test sets is gone for the next. Variables and functions set at
//! discovery are gone by the run, as Pester's are.
//!
//! What it doesn't do it refuses by name in the translation, so tests never pass or fail where Pester's wouldn't. A test
//! file it can't translate is run by PowerShell's own Pester when PowerShell is installed (that file only, its results
//! read back into the one run), and a setting it hasn't hands the whole run to PowerShell's Pester.

mod mock;
mod run;
mod should;

pub use mock::{mocked_program, run_mock};

use crate::ast::Block;
use crate::builtins::{Args, Builtin, Call};
use crate::shell::{Flow, Out, Res, Shell};
use crate::value::{Map, Value};
use std::path::PathBuf;
use std::rc::Rc;

/// The commands the translation of Pester's writes.
pub static COMMANDS: &[Builtin] = &[
    Builtin {
        name: "pester-describe",
        usage: "pester-describe name [--foreach values] [--skip value] [--tag tags] {block}",
        about: "Pester's Describe: a block of tests, found when Invoke-Pester discovers its file",
        run: describe,
    },
    Builtin {
        name: "pester-context",
        usage: "pester-context name [--foreach values] [--skip value] [--tag tags] {block}",
        about: "Pester's Context: a block of tests inside another",
        run: context,
    },
    Builtin { name: "pester-it", usage: "pester-it name [--foreach values] [--skip value] [--tag tags] {block}", about: "Pester's It: a test", run: it },
    Builtin {
        name: "pester-hook",
        usage: "pester-hook before-all|after-all|before-each|after-each|before-discovery {block}",
        about: "Pester's BeforeAll, AfterAll, BeforeEach, AfterEach and BeforeDiscovery",
        run: hook,
    },
    Builtin {
        name: "pester-should",
        usage: "pester-should operator [--not] [--expected value] [--because text] [--actual value] ...",
        about: "Pester's Should: fails the test running unless the input passes the operator (be, match, throw, invoke ...)",
        run: should::should,
    },
    Builtin {
        name: "pester-mock",
        usage: "pester-mock command {block} [--filter {block}]",
        about: "Pester's Mock: the command runs the block instead, while the block or test that mocked it runs",
        run: mock::mock,
    },
    Builtin {
        name: "pester-config",
        usage: "pester-config [settings]",
        about: "Pester's New-PesterConfiguration: Run, Filter and Output settings for pester-invoke",
        run: run::config,
    },
    Builtin {
        name: "pester-invoke",
        usage: "pester-invoke [--configuration config] [--path paths] [--output verbosity] [--passthru] [--full-name names]",
        about: "Pester's Invoke-Pester: discovers and runs the tests of *.Tests.ps1 files, giving their results with --passthru",
        run: run::invoke,
    },
];

/// The Pester release whose behaviour and messages the runner follows, which it says it is to scripts asking for
/// Pester's module.
const FOLLOWS: [i64; 3] = [6, 3, 0];

/// The runner as Get-Module lists Pester: its Name, Version and Path.
pub fn module() -> Value {
    let mut map = Map::new();
    map.insert("Name", Value::Str("Pester".into()));
    map.insert("Version", Value::Version(FOLLOWS.to_vec()));
    map.insert("Path", Value::Str("(built into proxsh)".into()));
    map.insert("ModuleBase", Value::Str("(built into proxsh)".into()));
    Value::map(map)
}

/// A test's result, as Pester names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    NotRun,
    Passed,
    Failed,
    Skipped,
}

impl Outcome {
    fn name(self) -> &'static str {
        match self {
            Outcome::NotRun => "NotRun",
            Outcome::Passed => "Passed",
            Outcome::Failed => "Failed",
            Outcome::Skipped => "Skipped",
        }
    }
}

/// Why a test, block or file failed: what it says, and where.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Failure {
    pub message: String,
    /// For an error that isn't Should's or Pester's own: the exception it's named as before its message
    pub exception: Option<&'static str>,
    pub file: String,
    pub line: usize,
    /// For Should's: the line it was written on, which Pester names
    pub written: Option<String>,
    /// For one read back from PowerShell's own Pester: the lines it gives for it, shown as they are
    pub shown: Option<Vec<String>>,
}

impl Failure {
    /// The lines Pester shows it as: its message, then where.
    fn lines(&self) -> Vec<String> {
        if let Some(shown) = &self.shown {
            return shown.clone();
        }
        let mut lines: Vec<String> = self.message.split('\n').map(|l| l.trim_end_matches('\r').to_string()).filter(|l| !l.is_empty()).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        if let Some(exception) = self.exception {
            lines[0] = format!("{exception}: {}", lines[0]);
        }
        match &self.written {
            Some(written) => lines.push(format!("at {}, {}:{}", written.trim(), self.file, self.line)),
            None if self.line > 0 => lines.push(format!("at <ScriptBlock>, {}:{}", self.file, self.line)),
            None => {}
        }
        lines
    }

    /// As Pester's ErrorRecord: text that is its message, with its Exception and ScriptStackTrace.
    fn record(&self) -> Value {
        let mut exception = Map::new();
        exception.insert("Message", Value::Str(self.message.clone()));
        let mut map = Map::new();
        map.insert("ToString", Value::Str(self.message.clone()));
        map.insert("Exception", Value::map(exception));
        map.insert("ScriptStackTrace", Value::Str(format!("at <ScriptBlock>, {}: line {}", self.file, self.line)));
        map.insert("FullyQualifiedErrorId", Value::Str(if self.exception.is_some() { "RuntimeException".into() } else { "PesterAssertionFailed".into() }));
        Value::map(map)
    }
}

/// A Describe or Context block (or a file's own, its root).
pub(crate) struct BlockNode {
    /// Its name with `<name>` filled in, and as written (which Pester's Path, and its filters, take)
    pub name: String,
    pub template: String,
    /// "Describe" or "Context"; empty for a file's root
    pub command: &'static str,
    pub parent: Option<usize>,
    pub file: usize,
    pub items: Vec<Item>,
    pub before_all: Vec<Rc<Block>>,
    pub after_all: Vec<Rc<Block>>,
    pub before_each: Vec<Rc<Block>>,
    pub after_each: Vec<Rc<Block>>,
    /// Its -ForEach item
    pub data: Option<Value>,
    pub skip: bool,
    pub line: usize,
    pub errors: Vec<Failure>,
    /// Written on the screen yet
    pub shown: bool,
    pub ms: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Item {
    Block(usize),
    Test(usize),
}

pub(crate) struct TestNode {
    pub name: String,
    pub template: String,
    pub block: usize,
    pub body: Rc<Block>,
    pub data: Option<Value>,
    pub skip: bool,
    pub line: usize,
    /// Chosen to run by the filters
    pub selected: bool,
    pub outcome: Outcome,
    pub ms: f64,
    pub errors: Vec<Failure>,
}

pub(crate) struct FileNode {
    pub path: PathBuf,
    pub lines: Option<crate::shell::LineMap>,
    /// Whether it runs with PowerShell's behaviors (`Script::powershell`)
    pub powershell: bool,
    /// Its PowerShell, line by line, for the lines Should failed on
    pub text: Vec<String>,
    pub root: usize,
    /// Why its discovery failed
    pub failed: Option<Failure>,
    pub ms: f64,
    /// Run by PowerShell's own Pester (a file the translator refuses), its results read back into the run
    pub foreign: bool,
}

/// A Pester run: the tests its files have, and where it is in them.
#[derive(Default)]
pub(crate) struct Runner {
    /// Finding the tests (running files and blocks' bodies), not running them
    pub discovering: bool,
    pub files: Vec<FileNode>,
    pub blocks: Vec<BlockNode>,
    pub tests: Vec<TestNode>,
    /// The blocks being discovered or run, the innermost last
    pub stack: Vec<usize>,
    /// The test running
    pub test: Option<usize>,
    /// The error Should or Pester itself stopped with last, to tell it from the script's own
    pub failure: Option<Failure>,
    pub mocks: Vec<mock::Mock>,
    pub calls: Vec<mock::Called>,
}

impl Runner {
    /// The full name of a test or block: its blocks' names and its own, joined by '.'.
    fn path_of(&self, block: usize, last: Option<&str>) -> Vec<String> {
        let mut names = Vec::new();
        let mut at = Some(block);
        while let Some(b) = at {
            if !self.blocks[b].command.is_empty() {
                names.push(self.blocks[b].name.clone());
            }
            at = self.blocks[b].parent;
        }
        names.reverse();
        names.extend(last.map(str::to_string));
        names
    }

    /// A test's or block's names as written, `<name>` left in.
    fn template_of(&self, block: usize, last: Option<&str>) -> Vec<String> {
        let mut names = Vec::new();
        let mut at = Some(block);
        while let Some(b) = at {
            if !self.blocks[b].command.is_empty() {
                names.push(self.blocks[b].template.clone());
            }
            at = self.blocks[b].parent;
        }
        names.reverse();
        names.extend(last.map(str::to_string));
        names
    }

    /// Each test inside a block, in the order written, its blocks' too.
    fn tests_in(&self, block: usize, found: &mut Vec<usize>) {
        for item in &self.blocks[block].items {
            match *item {
                Item::Test(t) => found.push(t),
                Item::Block(b) => self.tests_in(b, found),
            }
        }
    }
}

/// Takes the Pester run from the shell for a moment, giving it back after.
fn with_runner<T>(shell: &mut Shell, run: impl FnOnce(&mut Runner) -> T) -> Option<T> {
    shell.pester.as_deref_mut().map(run)
}

/// The error a Pester command stops with: kept so the run tells it from the script's own, and names it as Pester does.
pub(crate) fn stop(shell: &mut Shell, message: String, written: bool, exception: Option<&'static str>) -> Flow {
    let (file, line) = shell.place();
    let file = file.map(|f| crate::value::path_text(&f)).unwrap_or_default();
    let written = written.then(|| written_line(shell, &file, line)).flatten();
    let failure = Failure { message: message.clone(), exception, file, line, written, shown: None };
    with_runner(shell, |runner| runner.failure = Some(failure));
    Flow::Error(message)
}

/// The PowerShell line `line` of the file a test file's run has, or reads.
fn written_line(shell: &mut Shell, file: &str, line: usize) -> Option<String> {
    let known = with_runner(shell, |runner| {
        runner.files.iter().find(|f| crate::value::path_text(&f.path) == file).and_then(|f| f.text.get(line.checked_sub(1)?).cloned())
    })
    .flatten();
    known.or_else(|| std::fs::read_to_string(file).ok()?.lines().nth(line.checked_sub(1)?).map(str::to_string))
}

/// What an error stopping a test, block or file was: Should's or Pester's own as it said, the script's as an
/// exception where it stopped.
fn failure_of(shell: &mut Shell, flow: Flow) -> Result<Failure, Flow> {
    let message = match flow {
        Flow::Error(message) | Flow::Fail(message) => message,
        Flow::Break | Flow::Continue => "break or continue outside a loop".to_string(),
        // (Ctrl+C stops the whole run, as it stops Pester's, not only the test running; a test's own `throw
        // 'Interrupted'` is only that test's failure)
        Flow::Interrupted => return Err(Flow::Interrupted),
        other => return Err(other),
    };
    if let Some(kept) = with_runner(shell, |runner| runner.failure.take()).flatten()
        && kept.message == message
    {
        return Ok(kept);
    }
    let (file, line) = shell.place();
    let exception = if message.starts_with("The term '") { "CommandNotFoundException" } else { "RuntimeException" };
    Ok(Failure { message, exception: Some(exception), file: file.map(|f| crate::value::path_text(&f)).unwrap_or_default(), line, written: None, shown: None })
}

/// The items -ForEach (or -TestCases) gives: a list's items, or one value as one. None when it isn't given.
fn foreach_items(shell: &mut Shell, command: &str, name: &str, given: Option<&Value>, allow_empty: bool) -> Res<Option<Vec<Value>>> {
    let Some(given) = given else { return Ok(None) };
    let items = match given {
        Value::Null | Value::List(_) if allow_empty && !given.truthy() => return Ok(Some(Vec::new())),
        Value::Null => None,
        Value::List(items) if items.borrow().is_empty() => Some("an empty array"),
        _ => {
            return Ok(Some(match given.clone() {
                Value::List(items) => crate::value::owned(items).values,
                one => vec![one],
            }));
        }
    };
    let message = match items {
        None => format!(
            "{command} '{name}' was given $null for -ForEach. If the data comes from a variable, check that the variable is assigned in BeforeDiscovery. A variable assigned in BeforeAll does not exist yet while -ForEach is evaluated, because that happens during discovery. If $null is expected, use -AllowNullOrEmptyForEach on this {command}."
        ),
        Some(given) => format!("{command} '{name}' was given {given} for -ForEach. If {given} is expected, use -AllowNullOrEmptyForEach on this {command}."),
    };
    Err(stop(shell, message, false, None))
}

/// A name with `<name>` (a -ForEach item's key, or a variable), `<_>` (the item) and `<name.field>` filled in, as
/// Pester expands test and block names.
pub(crate) fn expand(shell: &Shell, name: &str, data: Option<&Value>) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else { break };
        let inside = &after[..close];
        if inside.is_empty() || !inside.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') {
            out.push_str(&rest[..=open]);
            rest = after;
            continue;
        }
        out.push_str(&rest[..open]);
        let mut parts = inside.split('.');
        let first = parts.next().unwrap_or_default();
        let mut value = match (first, data) {
            ("_", Some(item)) => item.clone(),
            // (`<_>` without an item of its own is its block's, as `$_` is)
            ("_", None) => shell.get_var("it"),
            (key, Some(Value::Map(map))) if map.borrow().get_loose(key).is_some() => map.borrow().get_loose(key).cloned().unwrap_or_default(),
            (key, _) => shell.get_var(&crate::translate::variable_name(key)),
        };
        for field in parts {
            value = value.field(field).unwrap_or_default();
        }
        out.push_str(&value_text(&value));
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

/// A value as PowerShell writes it in a string.
fn value_text(value: &Value) -> String {
    let was = crate::value::set_powershell_text(true);
    let text = match value {
        Value::Map(map) if map.borrow().1.is_table() => map.borrow().1.type_name().to_string(),
        other => other.to_text(),
    };
    crate::value::set_powershell_text(was);
    text
}

/// Sets a -ForEach item's keys as variables, and the item as `$_`.
fn set_data(shell: &mut Shell, data: Option<&Value>) {
    let Some(item) = data else { return };
    if let Value::Map(map) = item {
        for (key, value) in &map.borrow().0 {
            shell.set_var(&crate::translate::variable_name(key), value.clone());
        }
    }
    shell.set_var("it", item.clone());
}

/// A block given to a Pester command: an empty one is written as `{}`, which reads as an empty map.
pub(crate) fn block_of(value: &Value) -> Option<Rc<Block>> {
    match value {
        Value::Block(block) => Some(block.clone()),
        Value::Map(map) if map.borrow().0.is_empty() => Some(Rc::new(Block { stmts: Vec::new(), source: String::new() })),
        _ => None,
    }
}

/// A block command's name, body and settings.
struct BlockCall {
    name: String,
    body: Rc<Block>,
    foreach: Option<Value>,
    allow_empty: bool,
    skip: bool,
}

fn block_call(command: &str, call: Call) -> Res<BlockCall> {
    let mut args = Args::parse(command, call.args, &call.bare, &["foreach=", "skip=", "tag=*", "allow-empty"])?;
    let rest = args.take_rest();
    let (Some(name), Some(body)) = (rest.first(), rest.get(1).and_then(block_of)) else {
        return Err(Flow::Error(format!("{command}: needs a name and a block")));
    };
    Ok(BlockCall { name: name.to_text(), body, foreach: args.value("foreach").cloned(), allow_empty: args.has("allow-empty"), skip: args.value("skip").is_some_and(Value::truthy) })
}

fn describe(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    block(shell, call, out, "Describe")
}

fn context(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    block(shell, call, out, "Context")
}

/// A Describe or Context: discovered, its body run now to find its tests, once for each -ForEach item.
fn block(shell: &mut Shell, call: Call, out: &mut Out, command: &'static str) -> Res<()> {
    let found = block_call(&call.name.clone(), call)?;
    if shell.pester.is_none() {
        return run::run_alone(shell, out);
    }
    if !with_runner(shell, |r| r.discovering).unwrap_or(false) {
        return Err(Flow::Error(format!("{command} '{}' is inside a test or a set-up, where Pester can't have one", found.name)));
    }
    let line = shell.place().1;
    let items = foreach_items(shell, command, &found.name, found.foreach.as_ref(), found.allow_empty)?;
    for data in items.map(|items| items.into_iter().map(Some).collect()).unwrap_or_else(|| vec![None]) {
        let name = expand(shell, &found.name, data.as_ref());
        let id = with_runner(shell, |r| {
            let parent = *r.stack.last().expect("a file's root");
            let file = r.blocks[parent].file;
            let skip = found.skip || r.blocks[parent].skip;
            r.blocks.push(BlockNode {
                name,
                template: found.name.clone(),
                command,
                parent: Some(parent),
                file,
                items: Vec::new(),
                before_all: Vec::new(),
                after_all: Vec::new(),
                before_each: Vec::new(),
                after_each: Vec::new(),
                data: data.clone(),
                skip,
                line,
                errors: Vec::new(),
                shown: false,
                ms: 0.0,
            });
            let id = r.blocks.len() - 1;
            r.blocks[parent].items.push(Item::Block(id));
            r.stack.push(id);
            id
        })
        .expect("a run");
        shell.push_scope();
        set_data(shell, data.as_ref());
        let result = shell.run_block(&found.body, &mut Out::Discard);
        shell.pop_scope();
        with_runner(shell, |r| {
            if r.stack.last() == Some(&id) {
                r.stack.pop();
            }
        });
        match result {
            Ok(()) | Err(Flow::Return(_)) => {}
            Err(other) => return Err(other),
        }
    }
    Ok(())
}

/// An It: discovered as a test, once for each -ForEach item, its body run later by the run.
fn it(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let found = block_call("pester-it", call)?;
    if shell.pester.is_none() {
        return run::run_alone(shell, out);
    }
    if !with_runner(shell, |r| r.discovering).unwrap_or(false) {
        return Err(Flow::Error(format!("It '{}' is inside a test or a set-up, where Pester can't have one", found.name)));
    }
    let line = shell.place().1;
    let items = foreach_items(shell, "It", &found.name, found.foreach.as_ref(), found.allow_empty)?;
    for data in items.map(|items| items.into_iter().map(Some).collect()).unwrap_or_else(|| vec![None]) {
        let name = expand(shell, &found.name, data.as_ref());
        with_runner(shell, |r| {
            let block = *r.stack.last().expect("a file's root");
            let skip = found.skip || r.blocks[block].skip;
            r.tests.push(TestNode {
                name,
                template: found.name.clone(),
                block,
                body: found.body.clone(),
                data,
                skip,
                line,
                selected: true,
                outcome: Outcome::NotRun,
                ms: 0.0,
                errors: Vec::new(),
            });
            let id = r.tests.len() - 1;
            r.blocks[block].items.push(Item::Test(id));
        });
    }
    Ok(())
}

/// BeforeAll, AfterAll, BeforeEach and AfterEach, kept by the block they're in for the run; BeforeDiscovery's run
/// now, in the scope it's in, so what it sets is there for discovery.
fn hook(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let (Some(kind), Some(body)) = (call.args.first().map(Value::to_text), call.args.get(1).and_then(block_of)) else {
        return Err(Flow::Error("pester-hook: needs a kind and a block".into()));
    };
    if kind == "before-discovery" {
        if with_runner(shell, |r| !r.discovering).unwrap_or(false) {
            return Err(Flow::Error("BeforeDiscovery is inside a test or a set-up, where Pester can't have one".into()));
        }
        return match shell.run_block(&body, out) {
            Err(Flow::Return(_)) => Ok(()),
            other => other,
        };
    }
    if shell.pester.is_none() {
        return run::run_alone(shell, out);
    }
    let name = match kind.as_str() {
        "before-all" => "BeforeAll",
        "after-all" => "AfterAll",
        "before-each" => "BeforeEach",
        "after-each" => "AfterEach",
        other => return Err(Flow::Error(format!("pester-hook: no kind '{other}'"))),
    };
    let added = with_runner(shell, |r| {
        if !r.discovering {
            return false;
        }
        let block = &mut r.blocks[*r.stack.last().expect("a file's root")];
        match name {
            "BeforeAll" => block.before_all.push(body),
            "AfterAll" => block.after_all.push(body),
            "BeforeEach" => block.before_each.push(body),
            _ => block.after_each.push(body),
        }
        true
    })
    .unwrap_or(false);
    if !added {
        return Err(Flow::Error(format!("{name} is inside a test or a set-up, where Pester can't have one")));
    }
    Ok(())
}

#[cfg(test)]
#[path = "pester_tests.rs"]
mod tests;
