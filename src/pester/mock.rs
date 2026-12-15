//! Pester's Mock and Should -Invoke: a function or program a test mocks runs the mock's block instead (its
//! parameters bound as the function's are, or `$args` for a program's words) while the test or block that mocked it
//! runs, and each call is kept for Should -Invoke to count.

use super::{Runner, should::nicely, stop, with_runner};
use crate::ast::{Block, FnDef};
use crate::builtins::{Args, Call};
use crate::shell::{Flow, Out, Res, Shell, collapse};
use crate::value::Value;
use std::rc::Rc;

/// What a mock is for: it's gone once that test or block ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    Test(usize),
    Block(usize),
    /// Outside a Pester run: gone when the shell is
    Nothing,
}

pub(crate) struct Mock {
    pub command: String,
    pub body: Rc<Block>,
    pub filter: Option<Rc<Block>>,
    pub owner: Owner,
}

/// A call of a mocked command.
pub(crate) struct Called {
    pub command: String,
    /// Its parameters as bound (a program's words as `args`)
    pub params: Vec<(String, Value)>,
    pub test: Option<usize>,
    pub blocks: Vec<usize>,
    pub file: String,
    pub line: usize,
}

/// `pester-mock command {block} [--filter {block}]`: the command runs the block instead.
pub fn mock(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let mut args = Args::parse("pester-mock", call.args, &call.bare, &["filter="])?;
    let rest = args.take_rest();
    let Some(command) = rest.first().map(Value::to_text) else { return Err(Flow::Error("Mock: needs a command".into())) };
    let body = match rest.get(1) {
        None => Rc::new(Block { stmts: Vec::new(), source: String::new() }),
        Some(given) => super::block_of(given).ok_or_else(|| Flow::Error(format!("Mock {command}: needs a block, not a {}", given.type_name())))?,
    };
    let filter = match args.value("filter") {
        None => None,
        Some(given) => Some(super::block_of(given).ok_or_else(|| Flow::Error(format!("Mock {command}: -ParameterFilter needs a block, not a {}", given.type_name())))?),
    };
    if shell.pester.is_none() {
        return Err(Flow::Error(format!("Mock {command}: mocks are Pester's, made in a test or its set-up while Invoke-Pester runs it")));
    }
    with_runner(shell, |r| {
        let owner = match (r.test, r.stack.last()) {
            (Some(test), _) => Owner::Test(test),
            (None, Some(&block)) => Owner::Block(block),
            (None, None) => Owner::Nothing,
        };
        r.mocks.push(Mock { command, body, filter, owner });
    });
    Ok(())
}

/// A program a test mocks, as a function of its name that the mock stands in for (none when it isn't mocked).
pub fn mocked_program(shell: &Shell, name: &str) -> Option<Rc<FnDef>> {
    let runner = shell.pester.as_deref()?;
    runner.mocks.iter().any(|m| m.command.eq_ignore_ascii_case(name)).then(|| {
        Rc::new(FnDef { name: name.to_string(), params: Default::default(), body: Rc::new(Block { stmts: Vec::new(), source: String::new() }) })
    })
}

/// A function call a mock stands in for: its call kept, and the mock whose filter takes it (the last made first, then
/// the last made without one) run in the function's scope, its parameters bound. None when nothing mocks it.
pub fn run_mock(shell: &mut Shell, def: &FnDef, out: &mut Out) -> Option<Res<()>> {
    let runner = shell.pester.as_deref()?;
    let mocks: Vec<(Rc<Block>, Option<Rc<Block>>)> =
        runner.mocks.iter().filter(|m| m.command.eq_ignore_ascii_case(&def.name)).map(|m| (m.body.clone(), m.filter.clone())).collect();
    if mocks.is_empty() {
        return None;
    }
    let mut params: Vec<(String, Value)> = def.params.iter().map(|p| (p.name.clone(), shell.get_var(&p.variable()))).collect();
    if def.params.is_empty() {
        params.push(("args".to_string(), shell.get_var("args")));
    }
    let (file, line) = shell.place();
    let file = file.map(|f| crate::value::path_text(&f)).unwrap_or_default();
    with_runner(shell, |r| {
        let called = Called { command: def.name.clone(), params: params.clone(), test: r.test, blocks: r.stack.clone(), file, line };
        r.calls.push(called);
    });
    Some(run_chosen(shell, def, &mocks, &params, out))
}

fn run_chosen(shell: &mut Shell, def: &FnDef, mocks: &[(Rc<Block>, Option<Rc<Block>>)], params: &[(String, Value)], out: &mut Out) -> Res<()> {
    let mut chosen = None;
    for (body, filter) in mocks.iter().rev() {
        if let Some(filter) = filter
            && holds(shell, filter)?
        {
            chosen = Some(body.clone());
            break;
        }
    }
    let chosen = chosen.or_else(|| mocks.iter().rev().find(|(_, f)| f.is_none()).map(|(b, _)| b.clone()));
    let Some(body) = chosen else {
        let filters: Vec<String> = mocks.iter().filter_map(|(_, f)| f.as_ref()).map(|f| format!("    {{{}}}  bound parameters: {}", f.source, bound_text(params))).collect();
        let message = format!(
            "No mock for command '{0}' matched the call: none of the parameter filters matched, and there is no default mock to fall back to. Add a default mock (e.g. `Mock {0} {{ ... }}`) or adjust an existing -ParameterFilter.\n\nThe following parameter filters were evaluated and did not match:\n{1}",
            def.name,
            filters.join("\n")
        );
        return Err(Flow::Error(message));
    };
    shell.run_block(&body, out)
}

fn bound_text(params: &[(String, Value)]) -> String {
    params.iter().map(|(k, v)| format!("{k} = {}", super::value_text(v))).collect::<Vec<_>>().join(", ")
}

/// Whether a filter block's output holds, run in the scope it's in.
fn holds(shell: &mut Shell, filter: &Block) -> Res<bool> {
    let status = shell.status;
    let mut out = Out::Capture(Vec::new());
    let result = shell.run_block(filter, &mut out);
    shell.status = status;
    match result {
        Ok(()) => {}
        Err(Flow::Return(value)) => return Ok(value.truthy()),
        Err(other) => return Err(other),
    }
    let Out::Capture(values) = out else { unreachable!("captured") };
    Ok(collapse(values).truthy())
}

/// Whether a kept call's parameters pass a filter, run with them as variables.
fn passes(shell: &mut Shell, called: &[(String, Value)], filter: &Block) -> Res<bool> {
    shell.push_scope();
    for (name, value) in called {
        shell.set_var(name, value.clone());
    }
    let result = holds(shell, filter);
    shell.pop_scope();
    result
}

/// The calls Should -Invoke counts: the test's (or with `-Scope Describe` or `Context`, or outside a test, its
/// block's), as Pester counts them.
fn in_scope(runner: &Runner, scope: Option<&str>, called: &Called) -> bool {
    let block_of = |command: Option<&str>| -> Option<usize> {
        runner.stack.iter().rev().copied().find(|&b| command.is_none_or(|c| runner.blocks[b].command.eq_ignore_ascii_case(c)))
    };
    match (scope.map(str::to_lowercase).as_deref(), runner.test) {
        (None | Some("it"), Some(test)) => called.test == Some(test),
        (Some(kind @ ("describe" | "context")), _) => block_of(Some(kind)).is_some_and(|b| called.blocks.contains(&b)),
        _ => block_of(None).is_none_or(|b| called.blocks.contains(&b)),
    }
}

fn times(count: usize) -> String {
    if count == 1 { "1 time".into() } else { format!("{count} times") }
}

/// Should -Invoke: whether the command was called as often as said, with parameters the filter takes. The failure's
/// message when it wasn't.
pub(crate) fn should_invoke(shell: &mut Shell, args: &Args, negate: bool, because: &str) -> Res<Option<String>> {
    let Some(command) = args.text("command") else { return Err(stop(shell, "Should -Invoke: needs a command's name".into(), true, None)) };
    let filter = args.value("filter").and_then(super::block_of);
    let given_times = args.value("times").and_then(Value::as_int);
    let wanted = given_times.unwrap_or(1).max(0) as usize;
    let exactly = args.has("exactly");
    let scope = args.text("scope");
    let mocked = with_runner(shell, |r| r.mocks.iter().any(|m| m.command.eq_ignore_ascii_case(&command)) || r.calls.iter().any(|c| c.command.eq_ignore_ascii_case(&command)));
    if mocked != Some(true) {
        return Err(stop(shell, format!("Should -Invoke: Could not find Mock for command {command}"), true, None));
    }
    let history: Vec<Seen> = with_runner(shell, |r| {
        r.calls.iter().filter(|c| c.command.eq_ignore_ascii_case(&command) && in_scope(r, scope.as_deref(), c)).map(|c| (c.params.clone(), c.file.clone(), c.line)).collect()
    })
    .unwrap_or_default();
    let mut matching = Vec::new();
    for (i, (params, _, _)) in history.iter().enumerate() {
        let passed = match &filter {
            Some(filter) => passes(shell, params, filter)?,
            None => true,
        };
        if passed {
            matching.push(i);
        }
    }
    let count = matching.len();
    let failure: Option<(String, String)> = if negate {
        if given_times.is_none() && !exactly && count >= 1 {
            Some(("not to be called".into(), format!("but it was called {}", times(count))))
        } else if count == wanted && (exactly || given_times.is_none()) {
            Some((format!("not to be called exactly {}", times(wanted)), "but it was".into()))
        } else if count >= wanted && !exactly {
            Some((format!("to be called less than {}", times(wanted)), format!("but was called {}", times(count))))
        } else {
            None
        }
    } else if count != wanted && (exactly || wanted == 0) {
        Some((format!("to be called {} exactly", times(wanted)), format!("but was called {}", times(count))))
    } else if count < wanted {
        Some((format!("to be called at least {}", times(wanted)), format!("but was called {}", times(count))))
    } else {
        None
    };
    let Some((expected, but)) = failure else { return Ok(None) };
    let mut performed = String::from("Performed invocations:");
    if history.is_empty() {
        performed.push_str("\n  <none>");
    }
    for (i, (params, file, line)) in history.iter().enumerate() {
        let marker = if matching.contains(&i) { "[*]" } else { "[ ]" };
        let words: Vec<String> = params.iter().map(|(k, v)| format!("-{k} {}", nicely(v))).collect();
        let words = if words.is_empty() { String::new() } else { format!(" {}", words.join(" ")) };
        performed.push_str(&format!("\n  {marker} {command}{words} from {file}:{line}"));
    }
    Ok(Some(format!("Expected {command} {expected},{because} {but}\n{performed}")))
}

/// A call Should -Invoke looks at: its parameters, and the file and line it was made at.
type Seen = (Vec<(String, Value)>, String, usize);

/// The mocks a test or block made, gone as it ends.
pub(crate) fn end_mocks(runner: &mut Runner, owner: Owner) {
    runner.mocks.retain(|m| m.owner != owner);
}

#[cfg(test)]
#[path = "mock_tests.rs"]
mod tests;
