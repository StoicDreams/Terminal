//! Writes PowerShell (as `powershell.rs` reads it) in Proxy Terminal's language, naming what it can't.

use super::powershell::*;
use std::collections::HashMap;
use std::rc::Rc;

#[path = "dotnet.rs"]
mod dotnet;
#[path = "portable.rs"]
mod portable;
#[cfg(feature = "pester")]
#[path = "pester.rs"]
mod pester;

/// A function the script defines: its name as written and its parameters.
#[derive(Clone)]
struct FnInfo {
    name: String,
    params: Params,
    /// Which parameters the function changes what they hold, passed by reference so the caller sees it
    by_ref: Vec<bool>,
}

/// The cmdlets that take an item piped to them as their path, when given none (Get-ChildItem's `ls` takes its input
/// itself).
const PIPED_PATH_CMDLETS: &[&str] = &[
    "get-item", "gi", "test-path", "split-path", "resolve-path", "rvpa", "copy-item", "cpi", "copy", "cp", "move-item", "mi",
    "move", "mv", "rename-item", "ren", "rni", "remove-item", "ri", "rm", "del", "erase", "rmdir", "rd", "join-path",
    "get-filehash", "set-location", "cd", "sl", "chdir", "push-location", "pushd", "get-content", "gc", "cat", "type",
    "set-content", "sc", "add-content", "ac", "clear-content", "clc", "get-itemproperty", "gp", "invoke-item", "ii",
    "unblock-file", "import-powershelldatafile",
];

/// Whether a path cmdlet's arguments give it a path: -Path or -LiteralPath, or a value that isn't a named parameter's.
fn gives_path(args: &[Arg]) -> bool {
    const SWITCHES: &[&str] = &[
        "recurse", "force", "container", "passthru", "leaf", "parent", "isabsolute", "qualifier", "noqualifier", "resolve",
        "relative", "raw", "wait", "nonewline", "asbytestream", "confirm", "whatif", "verbose", "debug", "isvalid",
        "extension", "leafbase", "file", "directory", "hidden", "readonly", "system", "name",
    ];
    let mut takes_value = false;
    for arg in args {
        match arg {
            Arg::Param(name, attached) => {
                let lower = name.to_lowercase();
                if matches!(lower.as_str(), "path" | "literalpath" | "pspath" | "lp") {
                    return true;
                }
                takes_value = attached.is_none() && !SWITCHES.contains(&lower.as_str());
            }
            Arg::Value(_) if takes_value => takes_value = false,
            Arg::Value(_) => return true,
        }
    }
    false
}

pub struct Emitter {
    pub problems: Vec<(usize, String)>,
    /// Whether a statement that can't be translated becomes one that fails when it runs (with what isn't translated),
    /// so the rest of the script still runs, as PowerShell runs a script up to a command it can't find
    lenient: bool,
    /// Arguments past a cmdlet's positional parameters, with the line and what's said if its translation never reads
    /// them: PowerShell refuses such an argument, where they were dropped.
    leftovers: Vec<(Rc<std::cell::Cell<bool>>, usize, String)>,
    pub scripts: Vec<String>,
    /// The scripts dot-sourced by a path written out (`Translation::sourced`)
    pub sourced: Vec<String>,
    functions: HashMap<String, FnInfo>,
    /// The script's classes, by their name in small letters
    classes: HashMap<String, String>,
    /// In a class's method, whose output is only what it returns
    in_method: bool,
    /// The script reads more of $PSBoundParameters than whether it has a name: its names are then kept as written
    pub reads_bound: bool,
    line: usize,
    /// In a Where-Object or ForEach-Object block: `$_` is `$it`
    it: bool,
    /// In a catch block: `$_` is `$error`
    catch: bool,
    /// In a trap's body, whose `$_` is the error's own reason (a .NET method's, not PowerShell's wrapping of it)
    trapping: bool,
    indent: usize,
    /// A cmdlet's -WhatIf, when set by a value: its condition, for the command to be only described when it holds
    whatif: Option<String>,
    /// What the script's variables were made as (.NET collections and the like), by name
    types: HashMap<String, dotnet::Kind>,
    /// A number for each name made up for the translation (loops' first-time flags and the like)
    made: usize,
    /// In a function's process block, where return ends one value's turn
    in_process: bool,
    /// The arguments of the command whose output a statement shows (for Select-String's lines as text)
    shown: Option<*const Arg>,
    /// In a switch's case: the variable holding the value matched, which `$_` is
    switch_var: Option<String>,
    /// The cmdlet being written was given -ErrorAction Stop
    stop_command: bool,
    /// A cmdlet after '|' in the pipeline being written was given -ErrorAction Stop, so the pipeline stops at a failure
    stop_pipeline: bool,
    /// The command being written pipes its output on to another
    piped_on: bool,
    /// The command being written starts its pipeline
    first_stage: bool,
    /// The command written gives a list whose items go on through the pipeline one by one (ConvertFrom-Json's)
    enumerate: bool,
    /// The aliases the script made (Set-Alias, New-Alias), by name in small letters, with the command each names
    aliases: HashMap<String, String>,
    /// While a job's script block is written: the `$using:` variables it reads from the script starting it
    usings: Option<Vec<Var>>,
    /// The command being written's arguments that are values joined by commas, as written, by their place: a program
    /// is given each as it is, as PowerShell gives it (`Command.verbatim`)
    verbatim: Vec<(usize, String)>,
    /// The script makes a Pester configuration (or runs Pester), whose settings it may set
    #[cfg(feature = "pester")]
    pester_configs: bool,
}

/// Emitted expression text and how tightly it holds together.
struct Ex {
    text: String,
    /// 2: a value on its own (a variable, a literal, parentheses); 1: `!x`; 0: an operator's
    prec: u8,
}

impl Ex {
    fn atom(text: impl Into<String>) -> Self {
        Self { text: text.into(), prec: 2 }
    }

    fn op(text: impl Into<String>) -> Self {
        Self { text: text.into(), prec: 0 }
    }

    /// The text, in parentheses unless it stands on its own.
    fn wrapped(self) -> String {
        match self.text.as_str() {
            // (As a command's argument `true` is text and `(true)` the command: a comparison gives the value)
            "true" => "(1 == 1)".into(),
            "false" => "(1 == 0)".into(),
            "null" => "(null)".into(),
            // (A map where a block could be read: in parentheses)
            _ if self.text.starts_with('{') => format!("({})", self.text),
            _ if self.prec >= 2 => self.text,
            _ => format!("({})", self.text),
        }
    }

    /// The text as a command's argument that keeps its kind: a number or list in parentheses, so it isn't text.
    fn arg(self) -> String {
        if self.prec >= 2 && (number_like(&self.text) || self.text.starts_with('[')) { format!("({})", self.text) } else { self.wrapped() }
    }
}

/// Variables Proxy Terminal gives meanings of its own, which a script's own are renamed from.
const RESERVED: &[&str] = &["it", "os", "error", "exitcode", "scriptdir", "scriptpath", "env", "matches_", "status", "pid", "arch", "input", "psbound"];

/// A PowerShell variable's name, as the translation names it: in small letters, Proxy Terminal's own names given a
/// `ps_` start, and PowerShell's automatic variables as the translation reads them. For a variable named as the script
/// runs (Get-Variable and Set-Variable given a name in a variable).
pub fn variable_name(name: &str) -> String {
    let lower = name.to_lowercase();
    match lower.as_str() {
        "lastexitcode" => "exitcode".into(),
        "psscriptroot" => "scriptdir".into(),
        "pscommandpath" => "scriptpath".into(),
        "home" => "HOME".into(),
        "psboundparameters" => "psbound".into(),
        _ if RESERVED.contains(&lower.as_str()) => format!("ps_{lower}"),
        _ => ident_name(lower),
    }
}

/// A script's own variable's or parameter's name, as the translation names it.
pub(crate) fn own_variable(name: &str) -> String {
    let lower = name.to_lowercase();
    match lower.as_str() {
        // (The parameters given: 2026-12-15, `F @PSBoundParameters` gave F nothing, and one set in it was lost)
        "psboundparameters" => "psbound".into(),
        _ if RESERVED.contains(&lower.as_str()) => format!("ps_{lower}"),
        _ => ident_name(lower),
    }
}

/// The name a script wrote (in small letters) for one the translation gave a `ps_` start.
pub(crate) fn written_name(name: &str) -> &str {
    name.strip_prefix("ps_").filter(|own| RESERVED.contains(own)).unwrap_or(name)
}

/// A name (in small letters) as a Proxy Terminal variable can be named: as it is when it is letters, digits and `_`,
/// else with a `psv_` start and each other character as `_` and its code (`${a;b}` was written `$a;b`, running `b`).
fn ident_name(lower: String) -> String {
    if !lower.is_empty() && lower.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return lower;
    }
    let mut name = String::from("psv_");
    for c in lower.chars() {
        if c.is_alphanumeric() || c == '_' {
            name.push(c);
        } else {
            name.push_str(&format!("_{:x}_", c as u32));
        }
    }
    name
}

/// Proxy Terminal's built-in commands that a program of the same name would be mistaken for.
const BUILTIN_NAMES: &[&str] = &[
    // (On Windows, where it's Stop-Process, the shell runs its own)
    "kill",
    "basename", "bool", "cat", "cd", "clear", "contains", "count", "cp", "date", "dirname", "each", "echo",
    "ends-with", "env", "eprint", "exists", "false", "first", "float", "format", "from-json", "get", "help", "history",
    "ignore", "index-of", "int", "join", "join-path", "last", "len", "like", "lines", "list", "ls", "lower", "math",
    "max", "measure", "min", "mkdir", "mv", "popd", "print", "pushd", "pwd", "range", "realpath", "regex-escape",
    "replace", "reverse", "rm", "round", "run", "run-own", "save", "set", "skip", "sleep", "sort", "source", "split",
    "starts-with", "stat", "str", "substr", "sum", "tempdir", "test", "to-json", "touch", "trim", "trim-end",
    "trim-start", "true", "unique", "upper", "where", "which", "tee", "uptime", "truncate", "compare", "zip", "unzip",
];

const CMDLET_VERBS: &[&str] = &[
    "Add", "Approve", "Assert", "Backup", "Block", "Checkpoint", "Clear", "Close", "Compare", "Complete", "Compress",
    "Confirm", "Connect", "Convert", "ConvertFrom", "ConvertTo", "Copy", "Debug", "Deny", "Disable", "Disconnect",
    "Dismount", "Edit", "Enable", "Enter", "Exit", "Expand", "Export", "Find", "Format", "Get", "Grant", "Group", "Hide",
    "Import", "Initialize", "Install", "Invoke", "Join", "Limit", "Lock", "Measure", "Merge", "Mount", "Move", "New",
    "Open", "Optimize", "Out", "Ping", "Pop", "Protect", "Publish", "Push", "Read", "Receive", "Redo", "Register",
    "Remove", "Rename", "Repair", "Request", "Reset", "Resize", "Resolve", "Restart", "Restore", "Resume", "Revoke",
    "Save", "Search", "Select", "Send", "Set", "Show", "Skip", "Sort", "Split", "Start", "Step", "Stop", "Submit",
    "Suspend", "Switch", "Sync", "Tee", "Test", "Trace", "Unblock", "Undo", "Uninstall", "Unlock", "Unprotect",
    "Unpublish", "Unregister", "Update", "Use", "Wait", "Watch", "Where", "ForEach", "Write",
];

/// A name written as a cmdlet's: an approved verb in capitals, a dash, then a noun (programs are written in small
/// letters, as update-desktop-database is).
fn is_cmdlet_name(name: &str) -> bool {
    let Some((verb, noun)) = name.split_once('-') else { return false };
    CMDLET_VERBS.iter().any(|v| v.eq_ignore_ascii_case(verb))
        && verb.starts_with(|c: char| c.is_uppercase())
        && noun.chars().next().is_some_and(char::is_alphabetic)
}

/// Text that stands as a bare word in a Proxy Terminal command.
fn bare_safe(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('#')
        && !text.starts_with('{')
        && !matches!(text, "true" | "false" | "null")
        && text.chars().all(|c| !c.is_whitespace() && c != MARK && !";|&<>(){}'\"$`\\".contains(c))
}

/// Whether a method's target could be `$null` as the script runs, so calling a method on it is checked: a literal, a
/// list or map made there and a method's result can't be.
pub(super) fn may_be_null(target: &Expr) -> bool {
    !matches!(target, Expr::Str { .. } | Expr::Int(_) | Expr::Float(_) | Expr::Array(_) | Expr::SubArray(_) | Expr::Hash { .. } | Expr::Invoke(..) | Expr::ScriptBlock(_))
}

/// Whether a program's name can be written as it is after `^`, where true, false and null are names like any other.
fn bare_safe_after_caret(text: &str) -> bool {
    matches!(text, "true" | "false" | "null") || bare_safe(text)
}

/// Text as a Proxy Terminal double-quoted string's inside.
fn escape_text(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '`' => out.push_str("\\`"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{1b}' => out.push_str("\\e"),
            '\0' => out.push_str("\\0"),
            // (The mark `unmark` takes out is written as its code, so text can't hold one)
            c if c.is_control() || c == MARK => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Text as a Proxy Terminal string: in single quotes when it can be (taken as written), else double.
fn quote(text: &str) -> String {
    // (Control characters, as an escape's, are always written as escapes: a translation printed must not change the
    // terminal it's printed in)
    let control = text.chars().any(|c| c.is_control() || c == MARK);
    if control {
        return format!("\"{}\"", escape_text(text));
    }
    if !text.contains('\'') && !text.contains('\\') && !text.contains('$') && !text.contains('"') && !text.contains('`') && !text.contains('\n') && !text.contains('\t') {
        format!("\"{text}\"")
    } else if !text.contains('\'') {
        format!("'{text}'")
    } else {
        format!("\"{}\"", escape_text(text))
    }
}

/// The name in `Env:NAME` (any case, a `\` or `/` after the colon too), as the text a cmdlet's path gives for an
/// environment variable: a name made as the script runs (`"Env:$name"`) keeps its parts. None for any other path.
fn env_drive_name(expr: &Expr) -> Option<Expr> {
    let (Expr::Str { parts, .. } | Expr::Bare(parts)) = expr else { return None };
    let Some(StrPart::Text(first)) = parts.first() else { return None };
    if !first.get(..4).is_some_and(|d| d.eq_ignore_ascii_case("env:")) {
        return None;
    }
    let mut rest = parts.clone();
    rest[0] = StrPart::Text(first[4..].trim_start_matches(['\\', '/']).to_string());
    Some(Expr::Str { parts: rest, expandable: true })
}

fn literal_text(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Str { parts, .. } | Expr::Bare(parts) => {
            let mut text = String::new();
            for part in parts {
                match part {
                    StrPart::Text(t) => text.push_str(t),
                    _ => return None,
                }
            }
            Some(text)
        }
        Expr::Int(n) => Some(n.to_string()),
        Expr::Float(f) => Some(f.to_string()),
        _ => None,
    }
}

/// Text Proxy Terminal reads as a number: digits, maybe with a sign, a point and an exponent.
/// An expression's text as one argument of a command: a list or a number in parentheses, so it isn't read as words or
/// a flag.
pub(super) fn as_arg(text: &str) -> String {
    if text.starts_with('[') || number_like(text) { format!("({text})") } else { text.to_string() }
}

fn number_like(text: &str) -> bool {
    text.parse::<f64>().is_ok() && text.chars().any(|c| c.is_ascii_digit())
}

fn number_text(f: f64) -> String {
    crate::value::float_text(f)
}

/// A cmdlet's parameters bound from its arguments.
struct Bound {
    named: HashMap<&'static str, Option<Expr>>,
    rest: Vec<Expr>,
    /// Whether the cmdlet's translation read the arguments no parameter took (see `Emitter::leftovers`)
    rest_read: Rc<std::cell::Cell<bool>>,
    quiet: bool,
}

impl Bound {
    /// The arguments past the cmdlet's positional parameters, for the cmdlets that take them (Write-Host's values).
    fn rest(&self) -> &[Expr] {
        self.rest_read.set(true);
        &self.rest
    }

    fn has(&self, key: &str) -> bool {
        self.named.contains_key(key)
    }

    fn get(&self, key: &str) -> Option<&Expr> {
        self.named.get(key).and_then(Option::as_ref)
    }
}

/// How a cmdlet's parameter is named and whether it is a switch.
struct Spec {
    names: &'static [&'static str],
    switch: bool,
}

const fn p(names: &'static [&'static str]) -> Spec {
    Spec { names, switch: false }
}

const fn sw(names: &'static [&'static str]) -> Spec {
    Spec { names, switch: true }
}

impl Emitter {
    pub fn new() -> Self {
        Self {
            problems: Vec::new(),
            lenient: false,
            leftovers: Vec::new(),
            scripts: Vec::new(),
            sourced: Vec::new(),
            functions: HashMap::new(),
            classes: HashMap::new(),
            in_method: false,
            reads_bound: false,
            line: 0,
            it: false,
            catch: false,
            trapping: false,
            indent: 0,
            whatif: None,
            types: HashMap::from([("psbound".to_string(), dotnet::Kind::Dict { generic: true })]),
            made: 0,
            in_process: false,
            shown: None,
            switch_var: None,
            stop_command: false,
            stop_pipeline: false,
            piped_on: false,
            first_stage: false,
            enumerate: false,
            aliases: HashMap::new(),
            usings: None,
            verbatim: Vec::new(),
            #[cfg(feature = "pester")]
            pester_configs: false,
        }
    }

    fn problem(&mut self, what: impl Into<String>) {
        let what = what.into();
        if !self.problems.iter().any(|(l, w)| *l == self.line && *w == what) {
            self.problems.push((self.line, what));
        }
    }

    /// The translation, each statement marked with its line in the PowerShell (see `unmark`).
    pub fn script(&mut self, block: &Block) -> String {
        self.collect_functions(block);
        let mut out = String::new();
        for text in self.statements(block) {
            out.push_str(&text);
            out.push('\n');
        }
        out
    }

    /// A comment as Proxy Terminal's: `#` lines, a `<# #>` block's lines without their shared indent.
    fn comment(&self, text: &str) -> String {
        // (A comment can't hold the mark `unmark` takes out: it is shown as a character that can't be read)
        let text = &text.replace(MARK, "\u{fffd}");
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() <= 1 {
            return format!("#{}", text.trim_end());
        }
        let lines: Vec<&str> = lines.into_iter().skip_while(|l| l.trim().is_empty()).collect();
        let last = lines.iter().rposition(|l| !l.trim().is_empty()).map(|i| i + 1).unwrap_or(0);
        let lines = &lines[..last];
        let indent = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
        let pad = self.pad();
        lines
            .iter()
            .map(|l| if l.trim().is_empty() { "#".to_string() } else { format!("# {}", l.get(indent..).unwrap_or(l.trim_start()).trim_end()) })
            .collect::<Vec<_>>()
            .join(&format!("\n{pad}"))
    }

    /// A block's statements, each as text, with a `trap` in it taking the errors of the rest.
    fn statements(&mut self, block: &Block) -> Vec<String> {
        let trap = block.stmts.iter().find_map(|s| match &s.kind {
            K::Trap(body) => Some(body.clone()),
            _ => None,
        });
        let Some(trap) = trap else {
            return block.stmts.iter().map(|s| (s.line, self.stmt(s))).filter(|(_, t)| !t.is_empty()).map(|(line, t)| marked(line, t)).collect();
        };
        // (The trap's body as a catch block: `break` stops the script with the error, `continue` goes on quietly,
        // and with neither the error is written and the script goes on with the next statement, as PowerShell does)
        let ends = trap.stmts.iter().find_map(|s| match &s.kind {
            K::Break => Some("break"),
            K::Continue => Some("continue"),
            _ => None,
        });
        let handler_block = Block { stmts: trap.stmts.iter().filter(|s| !matches!(s.kind, K::Break | K::Continue)).cloned().collect() };
        let was = std::mem::replace(&mut self.catch, true);
        let was_trapping = std::mem::replace(&mut self.trapping, true);
        let it = std::mem::replace(&mut self.it, false);
        let then = match ends {
            Some("break") => Some("throw $error".to_string()),
            Some(_) => None,
            None => Some("eprint -c red $error".to_string()),
        };
        let switch = self.switch_var.take();
        let mut handler = self.braces_then(&handler_block, then);
        // (A trap's $_ is the error's own reason: a .NET method's exception without PowerShell's wrapping)
        if handler.contains("$trap_error") {
            handler = handler.replacen("{\n", &format!("{{\n{}    let trap_error = (dotnet-inner $error)\n", self.pad()), 1);
        }
        self.trapping = was_trapping;
        self.catch = was;
        self.it = it;
        self.switch_var = switch;
        let rest: Vec<&S> = block.stmts.iter().filter(|s| !matches!(s.kind, K::Trap(_))).collect();
        if ends == Some("break") {
            let body = self.braces(&Block { stmts: rest.into_iter().cloned().collect() });
            return vec![marked(block.stmts.first().map_or(0, |s| s.line), format!("try {body} catch {handler}"))];
        }
        let mut out = Vec::new();
        for stmt in rest {
            let text = self.stmt(stmt);
            if text.is_empty() {
                continue;
            }
            // (Functions are defined as they are; their errors stop the statement calling them)
            if matches!(stmt.kind, K::Function { .. } | K::Params(_) | K::Comment(_)) {
                out.push(marked(stmt.line, text));
            } else {
                out.push(marked(stmt.line, format!("try {{ {text} }} catch {handler}")));
            }
        }
        out
    }

    fn collect_functions(&mut self, block: &Block) {
        for stmt in &block.stmts {
            match &stmt.kind {
                K::Class(class) => {
                    self.classes.insert(class.name.to_lowercase(), class.name.clone());
                }
                K::Function { name, params, body } => {
                    let by_ref = params.iter().map(|p| passed_by_ref(p, body)).collect();
                    self.functions.insert(name.to_lowercase(), FnInfo { name: function_name(name), params: params.clone(), by_ref });
                    self.collect_functions(body);
                }
                K::If { clauses, otherwise } => {
                    clauses.iter().for_each(|(_, b)| self.collect_functions(b));
                    if let Some(b) = otherwise {
                        self.collect_functions(b);
                    }
                }
                K::Try { body, catch, finally } => {
                    self.collect_functions(body);
                    for b in [catch, finally].into_iter().flatten() {
                        self.collect_functions(b);
                    }
                }
                _ => {}
            }
        }
    }

    fn pad(&self) -> String {
        "    ".repeat(self.indent)
    }

    /// A block in braces, its statements indented.
    fn braces(&mut self, block: &Block) -> String {
        self.braces_then(block, None)
    }

    /// A block in braces with a line of Proxy Terminal's after its statements.
    fn braces_then(&mut self, block: &Block, then: Option<String>) -> String {
        self.indent += 1;
        let mut lines = Vec::new();
        for text in self.statements(block) {
            lines.push(format!("{}{}", self.pad(), text));
        }
        if let Some(line) = then {
            lines.push(format!("{}{line}", self.pad()));
        }
        self.indent -= 1;
        if lines.is_empty() { "{ }".into() } else { format!("{{\n{}\n{}}}", lines.join("\n"), self.pad()) }
    }

    /// A block's statements on one line, for `(...)` and `$(...)`.
    fn inline(&mut self, block: &Block) -> String {
        let indent = self.indent;
        // (Comments are left out of a line that holds several statements, where a `#` would end it)
        let parts: Vec<String> = block.stmts.iter().filter(|s| !matches!(s.kind, K::Comment(_))).map(|s| self.stmt(s)).filter(|t| !t.is_empty()).collect();
        self.indent = indent;
        parts.join("; ")
    }

    /// An emitter that turns each statement it can't translate into one that fails when it runs (see `lenient`).
    pub fn lenient() -> Emitter {
        Emitter { lenient: true, ..Emitter::new() }
    }

    fn stmt(&mut self, stmt: &S) -> String {
        let before = self.problems.len();
        let text = self.stmt_kind(stmt);
        // (The innermost statement with the problem fails, so its block's other statements still run)
        match self.put_off(before, stmt.line) {
            Some(failure) => format!("throw {failure}"),
            None => text,
        }
    }

    /// The class a type names, when the script has it.
    fn class_of(&self, ty: &str) -> Option<String> {
        self.classes.get(&ty.to_lowercase()).cloned()
    }

    /// The variable holding a class's static property.
    fn class_prop(&self, ty: &str, name: &str) -> String {
        format!("ps_class_{}_{}", function_name(&ty.to_lowercase()), function_name(&name.to_lowercase())).replace('-', "_")
    }

    /// The function a class's static method is.
    fn class_method(&self, ty: &str, name: &str) -> String {
        format!("ps_class_{}_{}", function_name(&ty.to_lowercase()), function_name(&name.to_lowercase()))
    }

    /// A class whose properties and methods are all static: each property the script's own variable, each method a
    /// function putting out only what it returns.
    fn class(&mut self, class: &Class) -> String {
        if class.instance {
            self.problem(format!("the class {} (only a class whose properties and methods are all static is)", class.name));
            return String::new();
        }
        let mut lines = Vec::new();
        for prop in &class.props {
            let value = match &prop.default {
                Some(e) => {
                    let text = self.expr(e).wrapped();
                    match prop.ty.as_deref().map(str::to_lowercase).as_deref() {
                        Some("string") => format!("(str {text})"),
                        _ => text,
                    }
                }
                None => "null".into(),
            };
            lines.push(format!("global {} = {value}", self.class_prop(&class.name, &prop.name)));
        }
        for method in &class.methods {
            let params = self.params(&method.params);
            let was = std::mem::replace(&mut self.in_method, true);
            let it = std::mem::replace(&mut self.it, false);
            let catch = std::mem::replace(&mut self.catch, false);
            let body = self.function_body(&method.params, &method.body);
            self.in_method = was;
            self.it = it;
            self.catch = catch;
            lines.push(format!("fn {}({params}) {body}", self.class_method(&class.name, &method.name)));
        }
        lines.join(&format!("\n{}", self.pad()))
    }

    /// When the emitter is lenient, the problems found since there were `before`, taken to fail where they're
    /// reached instead: the text that the failure throws. The error names the statement's line itself, so another
    /// line is named only for a problem on it.
    fn put_off(&mut self, before: usize, line: usize) -> Option<String> {
        if !self.lenient || self.problems.len() == before {
            return None;
        }
        let found: Vec<(usize, String)> = self.problems.drain(before..).collect();
        let what: Vec<String> = found
            .iter()
            .map(|(at, what)| if *at == line || *at == 0 { format!("{what} isn't translated") } else { format!("line {at}: {what} isn't translated") })
            .collect();
        Some(quote(&format!("proxsh can't run this: {}", what.join("; "))))
    }

    fn stmt_kind(&mut self, stmt: &S) -> String {
        if stmt.line > 0 {
            self.line = stmt.line;
        }
        match &stmt.kind {
            // (A class's method puts out only what it returns: its other statements' output is dropped)
            K::Chain(chain) if self.in_method => {
                let text = self.chain_stmt(chain);
                // (A statement that sets a variable puts nothing out)
                let sets = ["let ", "global ", "script ", "var-", "ref-set "].iter().any(|p| text.starts_with(p));
                if text.is_empty() || sets { text } else { format!("{text} | ignore") }
            }
            K::Chain(chain) => self.chain_stmt(chain),
            K::Class(class) => self.class(class),
            K::Assign { target, op, value } => self.assign(target, op, value),
            K::If { clauses, otherwise } => {
                let mut text = String::new();
                for (i, (cond, body)) in clauses.iter().enumerate() {
                    // (An elseif's condition that isn't translated fails only when it's reached)
                    let before = self.problems.len();
                    let mut cond = self.condition(cond);
                    if i > 0
                        && let Some(failure) = self.put_off(before, stmt.line)
                    {
                        cond = format!("(throw {failure})");
                    }
                    let body = self.braces(body);
                    if i > 0 {
                        text.push_str(" else ");
                    }
                    text.push_str(&format!("if {cond} {body}"));
                }
                if let Some(body) = otherwise {
                    let body = self.braces(body);
                    text.push_str(&format!(" else {body}"));
                }
                text
            }
            K::Foreach { var, items, body } => {
                let var = self.var_name(var);
                let items = self.items(items);
                let body = self.braces(body);
                format!("for {var} in {items} {body}")
            }
            K::For { init, cond, step, body } => self.counting_for(init.as_deref(), cond.as_ref(), step.as_deref(), body),
            K::While { cond, body } => {
                let cond = self.condition(cond);
                let body = self.braces(body);
                format!("while {cond} {body}")
            }
            K::Do { body, cond, until } => {
                if has_loop_jump(body, true) {
                    self.problem("continue in a do loop");
                }
                let cond = self.condition(cond);
                let stop = if *until { format!("if {cond} {{ break }}") } else { format!("if !{} {{ break }}", wrap_cond(&cond)) };
                format!("loop {}", self.braces_then(body, Some(stop)))
            }
            K::Switch { value, options, cases } => {
                for option in options {
                    if !matches!(option.as_str(), "exact" | "casesensitive" | "regex" | "wildcard") {
                        self.problem(format!("switch -{option}"));
                    }
                }
                // (Each value the switch is given, in turn, is matched against every case, as PowerShell does: all
                // that match run, `break` ends the switch and `continue` goes to the next value)
                let case_sensitive = options.iter().any(|o| o == "casesensitive");
                let regex = options.iter().any(|o| o == "regex");
                let wildcard = options.iter().any(|o| o == "wildcard");
                let items = self.items(value);
                let var = self.made_name("switch");
                let matched = self.made_name("matched");
                let has_default = cases.iter().any(|(k, _)| k.is_none());
                let was_switch = self.switch_var.replace(var.clone());
                let was_it = std::mem::replace(&mut self.it, false);
                self.indent += 1;
                let inner = self.pad();
                let mut lines = Vec::new();
                if has_default {
                    lines.push(format!("{inner}let {matched} = false"));
                }
                let mut default_body = None;
                for (key, body) in cases {
                    let Some(key) = key else {
                        default_body = Some(body);
                        continue;
                    };
                    let test = match key {
                        Expr::ScriptBlock(block) => match block.stmts.as_slice() {
                            [S { kind: K::Chain(chain), .. }] => self.condition(chain),
                            _ => {
                                self.problem("a switch case that is a block of more than one statement");
                                "false".into()
                            }
                        },
                        _ if regex => {
                            let pattern = self.pattern(key, !case_sensitive);
                            format!("${var} =~ {pattern}")
                        }
                        _ if wildcard => {
                            let pattern = self.text_word(key);
                            format!("(${var} | like{} {pattern})", if case_sensitive { " -c" } else { "" })
                        }
                        // (Compared as text, as PowerShell's switch compares a value with a case: `switch (1) { '01' }`
                        // doesn't match, and any two hashtables do)
                        _ => {
                            let key = match literal_text(key).filter(|_| matches!(key, Expr::Str { .. })) {
                                Some(_) => self.expr(key).wrapped(),
                                None => format!("(str {})", self.expr(key).wrapped()),
                            };
                            let op = if case_sensitive { "==" } else { "eqi" };
                            format!("(str ${var}) {op} {key}")
                        }
                    };
                    let mark = has_default.then(|| format!("let {matched} = true"));
                    let body = self.braces_then_first(body, mark);
                    lines.push(format!("{inner}if {test} {body}"));
                }
                if let Some(body) = default_body {
                    let body = self.braces(body);
                    lines.push(format!("{inner}if !${matched} {body}"));
                }
                self.indent -= 1;
                self.switch_var = was_switch;
                self.it = was_it;
                if lines.is_empty() {
                    return format!("for {var} in ({items} | list) {{ }}");
                }
                format!("for {var} in ({items} | list) {{\n{}\n{}}}", lines.join("\n"), self.pad())
            }
            K::Function { name, params, body } => {
                let param_text = self.params(params);
                let it = std::mem::replace(&mut self.it, false);
                let catch = std::mem::replace(&mut self.catch, false);
                let body = self.function_body(params, body);
                self.it = it;
                self.catch = catch;
                format!("fn {}({param_text}) {body}", function_name(name))
            }
            K::Phase(name, block) => {
                // (A begin, process or end block outside a function: the script's own, run once)
                if name == "process" {
                    let was = std::mem::replace(&mut self.it, true);
                    let text = self.braces(block);
                    self.it = was;
                    format!("for it in (if $input {{ $input }} else {{ [null] }}) {text}")
                } else {
                    self.braces(block).trim_start_matches('{').trim_end_matches('}').trim().to_string()
                }
            }
            // (A block's statements take their trap; one inside $( ) or @( ) isn't translated)
            K::Trap(_) => {
                self.problem("trap inside $( ) or @( )");
                String::new()
            }
            K::Params(params) => {
                let text = format!("params({})", self.params(params));
                match self.param_casts(params) {
                    Some(casts) => format!("{text}\n{}{casts}", self.pad()),
                    None => text,
                }
            }
            K::Try { body, catch, finally } => {
                let mut text = format!("try {}", self.braces(body));
                if let Some(handler) = catch {
                    let was = std::mem::replace(&mut self.catch, true);
                    let it = std::mem::replace(&mut self.it, false);
                    // (`$_` in a catch is its error, even in a switch's case, 2026-12-10: it was the value switched on)
                    let switch = self.switch_var.take();
                    let handler = self.braces(handler);
                    self.catch = was;
                    self.it = it;
                    self.switch_var = switch;
                    text.push_str(&format!(" catch {handler}"));
                }
                if let Some(block) = finally {
                    text.push_str(&format!(" finally {}", self.braces(block)));
                }
                text
            }
            K::Throw(value) => match value {
                Some(chain) => format!("throw {}", self.value_chain(chain)),
                None if self.catch => "throw $error".into(),
                None => "throw \"ScriptHalted\"".into(),
            },
            // (return in a process block ends only that value's turn)
            K::Return(value) if self.in_process => match value {
                Some(chain) => format!("{}; continue", self.value_chain(chain)),
                None => "continue".into(),
            },
            K::Return(value) => match value {
                Some(chain) => format!("return {}", self.value_chain(chain)),
                None => "return".into(),
            },
            K::Exit(value) => match value {
                Some(chain) => format!("exit {}", self.value_chain(chain)),
                None => "exit 0".into(),
            },
            K::Break => "break".into(),
            K::Continue => "continue".into(),
            K::Comment(text) => self.comment(text),
            K::Unsupported(what) => {
                self.problem(what.clone());
                String::new()
            }
        }
    }

    /// A function's body: as it is, or its begin, process and end blocks, the process block run for each value piped
    /// to it (once when none is), with `$_` and its pipeline parameter that value.
    fn function_body(&mut self, params: &[Param], body: &Block) -> String {
        let phase = |name: &str| {
            body.stmts.iter().find_map(|s| match &s.kind {
                K::Phase(n, b) if n == name => Some(b.clone()),
                _ => None,
            })
        };
        // (A clean block runs last, as an end block does)
        let end = match (phase("end"), phase("clean")) {
            (Some(mut end), Some(clean)) => {
                end.stmts.extend(clean.stmts);
                Some(end)
            }
            (end, clean) => end.or(clean),
        };
        let (begin, process) = (phase("begin"), phase("process"));
        let mut casts = self.param_casts(params);
        // (A parameter it changes may be given by reference: its value read from there, and put back at the end)
        let by_ref: Vec<String> = params.iter().filter(|p| passed_by_ref(p, body)).map(|p| self.var_name(&p.name)).collect();
        if !by_ref.is_empty() {
            let reads: Vec<String> = by_ref.iter().map(|n| format!("let ps_ref_{n} = ${n}; let {n} = (ref-get ${n})")).collect();
            let writes: Vec<String> = by_ref.iter().map(|n| format!("ref-set $ps_ref_{n} ${n}")).collect();
            let first = match casts.take() {
                Some(c) => format!("{}; {c}", reads.join("; ")),
                None => reads.join("; "),
            };
            self.indent += 1;
            let pad = self.pad();
            let inner = if begin.is_none() && process.is_none() && end.is_none() { self.braces(body) } else { self.phases(params, None, begin, process, end) };
            self.indent -= 1;
            return format!("{{\n{pad}{first}\n{pad}try {inner} finally {{ {} }}\n{}}}", writes.join("; "), self.pad());
        }
        if begin.is_none() && process.is_none() && end.is_none() {
            // (A parameter taking the pipeline holds what was piped, its last item, in a function with no process
            // block, as PowerShell binds it: 2026-12-11, `$obj | Get-KeyValues` ran with its parameter empty)
            let piped: Vec<String> = params.iter().filter(|p| p.pipeline).map(|p| format!("if $input {{ let {} = ($input | last){} }}", self.var_name(&p.name), self.binds(&p.name, "($input | last)"))).collect();
            let casts = match (piped.is_empty(), casts) {
                (true, casts) => casts,
                (false, Some(casts)) => Some(format!("{}; {casts}", piped.join("; "))),
                (false, None) => Some(piped.join("; ")),
            };
            return self.braces_then_first(body, casts);
        }
        self.phases(params, casts, begin, process, end)
    }

    /// A parameter bound from the pipeline added to $PSBoundParameters, when the script reads that.
    fn binds(&self, name: &str, value: &str) -> String {
        if self.reads_bound { format!("; let psbound[{}] = {value}", quote(name)) } else { String::new() }
    }

    /// A function's begin, process and end blocks in braces, after its parameters' casts.
    fn phases(&mut self, params: &[Param], casts: Option<String>, begin: Option<Block>, process: Option<Block>, end: Option<Block>) -> String {
        let mut text_lines = Vec::new();
        self.indent += 1;
        let pad = self.pad();
        if let Some(casts) = casts {
            text_lines.push(format!("{pad}{casts}"));
        }
        if let Some(b) = &begin {
            for line in self.statements(b) {
                text_lines.push(format!("{pad}{line}"));
            }
        }
        if let Some(p) = &process {
            let piped = params.iter().find(|p| p.pipeline);
            let source = match piped {
                Some(param) => format!("(if $input {{ $input }} else {{ [${}] }})", self.var_name(&param.name)),
                None => "(if $input { $input } else { [null] })".to_string(),
            };
            let bind = piped.map(|param| {
                let binds = self.binds(&param.name, "$it");
                let mut given: Vec<String> = self.checks(param, "null");
                if !binds.is_empty() {
                    given.insert(0, binds.trim_start_matches("; ").to_string());
                }
                let given = if given.is_empty() { String::new() } else { format!("; if $input {{ {} }}", given.join("; ")) };
                format!("let {} = $it{given}", self.var_name(&param.name))
            });
            let was = std::mem::replace(&mut self.it, true);
            let in_process = std::mem::replace(&mut self.in_process, true);
            let block = self.braces_then_first(p, bind);
            self.in_process = in_process;
            self.it = was;
            text_lines.push(format!("{pad}for it in {source} {block}"));
        }
        if let Some(e) = &end {
            for line in self.statements(e) {
                text_lines.push(format!("{pad}{line}"));
            }
        }
        self.indent -= 1;
        if text_lines.is_empty() { "{ }".into() } else { format!("{{\n{}\n{}}}", text_lines.join("\n"), self.pad()) }
    }

    /// A block in braces with a line of Proxy Terminal's before its statements.
    fn braces_then_first(&mut self, block: &Block, first: Option<String>) -> String {
        self.indent += 1;
        let mut lines = Vec::new();
        if let Some(line) = first {
            lines.push(format!("{}{line}", self.pad()));
        }
        for text in self.statements(block) {
            lines.push(format!("{}{}", self.pad(), text));
        }
        self.indent -= 1;
        if lines.is_empty() { "{ }".into() } else { format!("{{\n{}\n{}}}", lines.join("\n"), self.pad()) }
    }

    /// Parameters made the types they're written with, as PowerShell makes an argument given as text: `[int]$n`
    /// a number. A [ref] parameter is noted, for its .Value. One line, or none when no parameter needs it.
    fn param_casts(&mut self, params: &[Param]) -> Option<String> {
        let mut lines = Vec::new();
        // ($PSBoundParameters names them as the script declares them, where the translation's are in small letters:
        // 2026-12-15, its keys joined or made JSON were in small letters)
        if self.reads_bound && params.iter().any(|p| p.name.chars().any(char::is_uppercase)) {
            let names: Vec<String> = params.iter().map(|p| quote(&p.name)).collect();
            lines.push(format!("let psbound = (clone --names ([{}]) $psbound)", names.join(", ")));
        }
        // (A mandatory parameter given nothing stops it before it starts, as PowerShell does when it can't ask for it,
        // naming each one missing; one bound from the pipeline is given its value later)
        let mandatory: Vec<String> = params.iter().filter(|p| p.mandatory && !p.pipeline).map(|p| quote(&p.name)).collect();
        if !mandatory.is_empty() {
            lines.push(format!(
                "let ps_missing = ([{}] | where {{ !($it ini (dotnet-target $psbound)) }}); if $ps_missing {{ throw (\"Cannot process command because of one or more missing mandatory parameters: \" + ($ps_missing | join \" \") + \".\") }}",
                mandatory.join(", ")
            ));
        }
        for param in params {
            let Some(ty) = &param.ty else { continue };
            let name = self.var_name(&param.name);
            let lower = ty.to_lowercase();
            let lower = lower.trim_start_matches("system.");
            // (A number out of the type's range is refused, as PowerShell refuses binding it)
            if let Some(of) = whole_type(lower) {
                lines.push(format!("let {name} = {}", whole_cast(of, &format!("${name}"))));
                continue;
            }
            let cast = match lower {
                "double" | "float" | "single" | "decimal" => "float",
                "string" => "str",
                "bool" | "boolean" => "bool",
                "string[]" | "int[]" | "object[]" | "array" | "double[]" | "long[]" => "list",
                "ref" => {
                    self.types.insert(name, dotnet::Kind::Ref);
                    continue;
                }
                "version" => "version",
                // (A parameter typed as a collection or text builder has that kind's methods)
                _ => {
                    if let Some(kind) = dotnet::kind_of_type(ty, &[]) {
                        self.types.insert(name, kind);
                    }
                    continue;
                }
            };
            // (A list parameter given nothing stays null, as PowerShell leaves it; a string given nothing is empty)
            lines.push(match cast {
                "list" => format!("if null != ${name} {{ let {name} = (${name} | list) }}"),
                "float" | "bool" | "str" => format!("let {name} = ({cast} ${name})"),
                _ => format!("if null != ${name} {{ let {name} = ({cast} ${name}) }}"),
            });
        }
        // (Checked once they're of their types, as PowerShell checks them, and only when given: a default isn't.
        // 2026-12-15, `-Environment bogus` ran a script whose ValidateSet hasn't it)
        for param in params {
            lines.extend(self.checks(param, "$psbound"));
        }
        if lines.is_empty() { None } else { Some(lines.join("; ")) }
    }

    fn params(&mut self, params: &Params) -> String {
        let list = params
            .iter()
            .map(|p| {
                let mut name = self.var_name(&p.name);
                for alias in p.aliases.iter().filter(|a| is_word(a)) {
                    name.push_str(&format!("|{}", alias.to_lowercase()));
                }
                if p.switch {
                    match &p.default {
                        Some(default) => format!("--{name} = {}", self.expr(default).wrapped()),
                        None => format!("--{name}"),
                    }
                } else if p.remaining {
                    // (Every argument no other parameter takes: a program's wrapper passes them on with @rest.
                    // 2026-12-14: it had only the first)
                    match &p.default {
                        Some(default) => format!("...{name} = {}", self.expr(default).wrapped()),
                        None => format!("...{name}"),
                    }
                } else if let Some(default) = &p.default {
                    format!("{name} = {}", self.expr(default).wrapped())
                } else {
                    name
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        if !params.advanced {
            return list;
        }
        // (The ones filled by place, in order, and no argument more: 2026-12-15, a Position was ignored, so a
        // parameter given only by name took the first argument)
        let places: Vec<String> = params.places().into_iter().map(|i| format!(" {}", self.var_name(&params[i].name))).collect();
        format!("{list};{}", places.join(","))
    }

    /// A parameter's checks ([ValidateSet()] and the like, and a mandatory one given nothing), each a command that fails
    /// as PowerShell refuses the argument. `given`: what says whether it was given, `null` when it was.
    fn checks(&mut self, param: &Param, given: &str) -> Vec<String> {
        let name = self.var_name(&param.name);
        let start = format!("param-check {} {given} ${name}", quote(&param.name));
        let mut lines = Vec::new();
        if param.mandatory && !param.switch {
            let ty = param.ty.as_deref().unwrap_or("").to_lowercase();
            let ty = ty.trim_start_matches("system.");
            let of = match ty {
                "string" => "text",
                "string[]" => "texts",
                _ if ty.ends_with("[]") => "list",
                _ => "value",
            };
            let allowed: Vec<&str> = param.checks.iter().filter_map(|c| c.name.strip_prefix("allow")).collect();
            let allow = if allowed.is_empty() { String::new() } else { format!(" --allow {}", quote(&allowed.join(" "))) };
            lines.push(format!("{start} --mandatory {of}{allow}"));
        }
        for check in &param.checks {
            let mut args: Vec<String> = Vec::new();
            for arg in &check.args {
                if check.name != "validatescript" {
                    args.push(self.expr(arg).wrapped());
                }
            }
            let list = format!("([{}])", args.join(", "));
            let mut text = match check.name.as_str() {
                "validateset" => format!("{start} --set {list}"),
                "validaterange" => format!("{start} --range {list}"),
                "validatelength" => format!("{start} --length {list}"),
                "validatecount" => format!("{start} --count {list}"),
                "validatepattern" if args.len() == 1 => format!("{start} --pattern ({})", args[0]),
                "validatescript" => match check.args.first() {
                    Some(Expr::ScriptBlock(block)) => {
                        let source = check.text.trim().strip_prefix('{').and_then(|t| t.rsplit_once('}')).map_or("", |(t, _)| t);
                        format!("{start} --source {} --script {}", quote(source), self.it_block(block))
                    }
                    _ => {
                        self.problem("[ValidateScript()] without a block");
                        continue;
                    }
                },
                "validatenotnull" => format!("{start} --not null"),
                "validatenotnullorempty" => format!("{start} --not empty"),
                "validatenotnullorwhitespace" => format!("{start} --not blank"),
                // (What a mandatory one may be, above; and where a path's drive or trust is checked, on Windows)
                _ => continue,
            };
            for (setting, value) in &check.named {
                match setting.as_str() {
                    "ignorecase" if matches!(value, Expr::Var(v) if v.name.eq_ignore_ascii_case("false")) => text.push_str(" --case-sensitive"),
                    "options" if !literal_text(value).is_some_and(|t| t.to_lowercase().contains("ignorecase")) => text.push_str(" --case-sensitive"),
                    "errormessage" => text.push_str(&format!(" --message {}", self.word(value))),
                    _ => {}
                }
            }
            lines.push(text);
        }
        lines
    }

    /// `for ($i = a; $i -lt b; $i++)`, as counting over a range.
    fn counting_for(&mut self, init: Option<&S>, cond: Option<&Chain>, step: Option<&S>, body: &Block) -> String {
        let counting = (|| {
            let Some(S { kind: K::Assign { target: Expr::Var(var), op, value }, .. }) = init else { return None };
            if op != "=" {
                return None;
            }
            let Value::Chain(start) = value.as_ref() else { return None };
            let start = single_expr(start)?;
            let cond = single_expr(cond?)?;
            let Expr::Binary(left, op, end) = cond else { return None };
            if !matches!(left.as_ref(), Expr::Var(v) if v.name.eq_ignore_ascii_case(&var.name)) {
                return None;
            }
            let up = match step.map(|s| &s.kind) {
                Some(K::Chain(c)) => match single_expr(c)? {
                    Expr::Postfix(v, op) | Expr::Unary(op, v) if matches!(v.as_ref(), Expr::Var(x) if x.name.eq_ignore_ascii_case(&var.name)) => op == "++",
                    _ => return None,
                },
                Some(K::Assign { target: Expr::Var(v), op, value }) if v.name.eq_ignore_ascii_case(&var.name) => {
                    let Value::Chain(by) = value.as_ref() else { return None };
                    if !matches!(single_expr(by)?, Expr::Int(1)) {
                        return None;
                    }
                    match op.as_str() {
                        "+=" => true,
                        "-=" => false,
                        _ => return None,
                    }
                }
                _ => return None,
            };
            let inclusive = match (op.as_str(), up) {
                ("lt", true) | ("gt", false) => false,
                ("le", true) | ("ge", false) => true,
                _ => return None,
            };
            Some((var.name.clone(), start.clone(), end.as_ref().clone(), inclusive, up))
        })();
        let general = match &counting {
            None => true,
            Some((name, ..)) => assigns(body, name),
        };
        if general {
            // (Any other for loop: its step run before each pass but the first, so continue still steps)
            let mut lines = Vec::new();
            if let Some(init) = init {
                lines.push(self.stmt(init));
            }
            let first = self.made_name("first");
            lines.push(format!("let {first} = true"));
            let pad = self.pad();
            self.indent += 1;
            let inner = self.pad();
            let mut head = Vec::new();
            if let Some(step) = step {
                let step = self.stmt(step);
                head.push(format!("{inner}if !${first} {{ {step} }}"));
            }
            head.push(format!("{inner}let {first} = false"));
            if let Some(cond) = cond {
                let cond = self.condition(cond);
                head.push(format!("{inner}if !{} {{ break }}", wrap_cond(&cond)));
            }
            self.indent -= 1;
            let body = self.braces(body);
            let body = if body == "{ }" { format!("\n{pad}}}") } else { body.strip_prefix('{').unwrap_or(&body).to_string() };
            lines.push(format!("loop {{\n{}{body}", head.join("\n")));
            return lines.join(&format!("\n{pad}"));
        }
        let Some((name, start, end, inclusive, up)) = counting else { unreachable!("general above") };
        let var = self.var_name(&name);
        let start = self.word(&start);
        let end = self.expr(&end).wrapped();
        let end = if inclusive { end } else if up { format!("({end} - 1)") } else { format!("({end} + 1)") };
        let body = self.braces(body);
        format!("for {var} in (range --{} {start} {end}) {body}", if up { "up" } else { "down" })
    }

    fn assign(&mut self, target: &Expr, op: &str, value: &Value) -> String {
        #[cfg(feature = "pester")]
        if let Some(setting) = self.pester_setting(target) {
            self.problem(setting);
            return String::new();
        }
        if op == "%=" || op == "??=" {
            self.problem(format!("the {op} assignment"));
            return String::new();
        }
        // ($Host.UI.RawUI.WindowTitle = ...: the window's title)
        if op == "="
            && is_host_raw_ui(target, "WindowTitle")
        {
            let value = self.value(value);
            return format!("ps-host --title (str {value})");
        }
        // (A class's static property: the script's own, set from anywhere)
        if let Expr::Static(ty, name) = target
            && self.class_of(ty).is_some()
        {
            let var = self.class_prop(ty, name);
            let value = self.value(value);
            return match op {
                "=" => format!("global {var} = {value}"),
                _ => format!("global {var} = ${var} {} {value}", &op[..1]),
            };
        }
        let proxy_op = match op {
            "=" => "=",
            "+=" => "+=",
            "-=" => "-=",
            "*=" => "*=",
            _ => "/=",
        };
        if let Expr::Var(var) = target {
            let lower = var.name.to_lowercase();
            match (var.scope.as_deref(), lower.as_str()) {
                (Some("env"), _) if !var.name.chars().all(|c| c.is_alphanumeric() || c == '_') => {
                    let text = self.value(value);
                    if op != "=" {
                        self.problem(format!("{op} on an environment variable named {}", var.name));
                    }
                    return format!("env-var --set {} ({text})", quote(&var.name));
                }
                (Some("env"), _) => {
                    let text = self.value(value);
                    if op != "=" {
                        return format!("export {} = ($env.{} {} ({text}))", var.name, var.name, &op[..1]);
                    }
                    return format!("export {} = ({text})", var.name);
                }
                (_, "erroractionpreference") => {
                    return match literal_of(value).map(|s| error_action(&s)).as_deref() {
                        Some("stop") => "set stop-on-error".into(),
                        Some("continue" | "silentlycontinue" | "ignore") => "set +stop-on-error".into(),
                        _ => {
                            self.problem("$ErrorActionPreference set to something other than Stop or Continue");
                            String::new()
                        }
                    };
                }
                (_, "psnativecommanduseerroractionpreference") => {
                    return match literal_of(value).as_deref() {
                        Some("true") => "set -e".into(),
                        _ => "set +e".into(),
                    };
                }
                (_, "progresspreference" | "verbosepreference" | "warningpreference" | "informationpreference" | "debugpreference") => {
                    return String::new();
                }
                // (Set so that commands only say what they'd do, or ask first: nothing here does either, and the files
                // they'd have left were deleted, 2026-12-22)
                (_, "whatifpreference") => {
                    if !matches!(value, Value::Chain(chain) if single_expr(chain).and_then(|e| self.switch_value(e)) == Some(false)) {
                        self.problem("$WhatIfPreference set to something other than $false");
                    }
                    return String::new();
                }
                (_, "confirmpreference") => {
                    if !literal_of(value).is_some_and(|s| matches!(s.to_lowercase().as_str(), "none" | "high")) {
                        self.problem("$ConfirmPreference set to something other than None or High");
                    }
                    return String::new();
                }
                (_, "null") => {
                    if let Value::Chain(chain) = value
                        && let Some(expr) = single_expr(chain)
                        && let Some(text) = self.statement_method(expr)
                    {
                        return text;
                    }
                    let text = self.value(value);
                    return format!("{text} | ignore");
                }
                _ => {}
            }
        }
        // ($a, $b = values: each variable one value, the last the rest)
        if let Expr::Array(targets) = target {
            let value_text = self.value(value);
            let all = self.made_name("values");
            let mut lines = vec![format!("let {all} = ({value_text} | list)")];
            for (i, t) in targets.iter().enumerate() {
                // ($null takes its value away)
                if matches!(t, Expr::Var(v) if v.scope.is_none() && v.name.eq_ignore_ascii_case("null")) {
                    continue;
                }
                let Some(path) = self.target(t) else {
                    self.problem("assigning to something other than variables");
                    return String::new();
                };
                let item = if i + 1 == targets.len() { format!("(${all} | skip {i} --keep-nulls)") } else { format!("${all}[{i}]") };
                lines.push(format!("let {path} = {item}"));
            }
            return lines.join(&format!("\n{}", self.pad()));
        }
        // ($PSStyle.OutputRendering: tables' headers in color or plain; its other settings color PowerShell's own
        // messages, which have no part here)
        if dotnet::rooted_at(target, "psstyle") {
            if matches!(target, Expr::Member(_, n) if n.eq_ignore_ascii_case("OutputRendering")) {
                return match literal_of(value).map(|v| v.to_lowercase()).as_deref() {
                    Some("plaintext") => "set +ps-colors".into(),
                    _ => "set ps-colors".into(),
                };
            }
            return String::new();
        }
        // ($process.ProcessorAffinity = mask: the process kept to those processors)
        if let Expr::Member(inner, name) = target
            && name.eq_ignore_ascii_case("ProcessorAffinity")
        {
            let value_text = self.value(value);
            let process = self.word(inner);
            return format!("proc-affinity --set ({value_text}) {process}");
        }
        // ($ref.Value = x: the variable it refers to set)
        if let Expr::Member(inner, name) = target
            && name.eq_ignore_ascii_case("Value")
            && self.kind_of(inner) == Some(dotnet::Kind::Ref)
        {
            let value_text = self.value(value);
            let reference = self.expr(inner).wrapped();
            return format!("ref-set {reference} ({value_text})");
        }
        // ($a = $b = 1: the inner assignment first, then the outer one given its variable's value)
        if let Value::Stmt(S { kind: K::Assign { target: inner, .. }, .. }) = value {
            let Value::Stmt(stmt) = value else { unreachable!("matched") };
            let first = self.stmt(stmt);
            let inner = inner.clone();
            let then = self.assign(target, op, &Value::Chain(Chain { first: Pipeline { elements: vec![Element::Expr(inner, Vec::new())] }, rest: Vec::new() }));
            return format!("{first}\n{}{then}", self.pad());
        }
        self.note_kind(target, value);
        let value_text = self.value(value);
        // ($global: the outermost scope; $script: the running script's own, which a script another called has too)
        let scope = match target {
            Expr::Var(Var { scope: Some(s), .. }) if s.eq_ignore_ascii_case("global") => Some("global"),
            Expr::Var(Var { scope: Some(s), .. }) if s.eq_ignore_ascii_case("script") => Some("script"),
            _ => None,
        };
        match self.target(target) {
            Some(path) if !path.contains(['.', '[']) && let Some(scope) = scope => format!("{scope} {path} {proxy_op} {value_text}"),
            Some(path) => format!("let {path} {proxy_op} {value_text}"),
            None => {
                self.problem("assigning to something other than a variable, its property or an index");
                String::new()
            }
        }
    }

    /// An assignment's target as `name.field[index]`.
    fn target(&mut self, target: &Expr) -> Option<String> {
        match target {
            Expr::Var(var) => {
                if var.name.eq_ignore_ascii_case("LASTEXITCODE") {
                    return Some("exitcode".into());
                }
                // ($_ is the item it stands for, so `$_.Done = 1` changes the item)
                if var.scope.is_none() && matches!(var.name.to_lowercase().as_str(), "_" | "psitem") {
                    return match self.var_ref(var) {
                        VarRef::Name(name) => Some(name),
                        VarRef::Expr(_) => None,
                    };
                }
                Some(self.var_name(&var.name))
            }
            Expr::Member(inner, name) if !is_word(name) => Some(format!("{}[{}]", self.target(inner)?, quote(name))),
            Expr::Member(inner, name) => Some(format!("{}.{}", self.target(inner)?, member_name(name))),
            Expr::Index(inner, index) => {
                let base = self.target(inner)?;
                Some(format!("{base}[{}]", self.expr(index).text))
            }
            Expr::Cast(_, inner) => self.target(inner),
            _ => None,
        }
    }

    /// An assignment's target as its variable's name and the keys and indexes of its part, as `var-set` takes them:
    /// `$a.b[0]` is `a` with `"b"` and `0`.
    pub(super) fn target_keys(&mut self, target: &Expr) -> Option<(String, Vec<String>)> {
        match target {
            Expr::Member(inner, name) => {
                let (var, mut keys) = self.target_keys(inner)?;
                let name = if is_word(name) { member_name(name) } else { name.clone() };
                keys.push(quote(&name));
                Some((var, keys))
            }
            Expr::Index(inner, index) => {
                let (var, mut keys) = self.target_keys(inner)?;
                keys.push(self.expr(index).wrapped());
                Some((var, keys))
            }
            Expr::Cast(_, inner) => self.target_keys(inner),
            other => Some((self.target(other)?, Vec::new())),
        }
    }

    /// What an assignment's right side is in Proxy Terminal.
    fn value(&mut self, value: &Value) -> String {
        let in_method = std::mem::replace(&mut self.in_method, false);
        let text = self.value_of(value);
        self.in_method = in_method;
        text
    }

    fn value_of(&mut self, value: &Value) -> String {
        match value {
            Value::Chain(chain) => self.value_chain(chain),
            Value::Stmt(stmt) => {
                let text = self.stmt(stmt);
                format!("({text})")
            }
        }
    }

    /// A chain whose value is wanted (for `let`, `return`, `throw`): expressions as they are.
    fn value_chain(&mut self, chain: &Chain) -> String {
        if chain.rest.is_empty()
            && let Some(expr) = single_expr(chain)
        {
            return self.expr(expr).text;
        }
        self.chain(chain)
    }

    /// A condition: an expression as it is, a command in parentheses so its output decides, as in PowerShell.
    fn condition(&mut self, chain: &Chain) -> String {
        if chain.rest.is_empty()
            && let Some(expr) = single_expr(chain)
        {
            return self.expr(expr).text;
        }
        format!("({})", self.chain(chain))
    }

    /// What a foreach or switch goes over.
    fn items(&mut self, chain: &Chain) -> String {
        if chain.rest.is_empty()
            && let Some(expr) = single_expr(chain)
        {
            return self.expr(expr).wrapped();
        }
        format!("({})", self.chain(chain))
    }

    fn chain_stmt(&mut self, chain: &Chain) -> String {
        // (A statement's last command shows its output: Select-String's as lines of text)
        let shown = match chain.first.elements.last() {
            Some(Element::Command(Command { args, .. })) if chain.rest.is_empty() => Some(args.as_ptr()),
            _ => None,
        };
        let was = std::mem::replace(&mut self.shown, shown);
        let text = self.chain_stmt_inner(chain);
        self.shown = was;
        text
    }

    fn chain_stmt_inner(&mut self, chain: &Chain) -> String {
        if chain.rest.is_empty() && chain.first.elements.len() == 1 {
            match &chain.first.elements[0] {
                Element::Expr(Expr::Postfix(target, op), r) | Element::Expr(Expr::Unary(op, target), r) if r.is_empty() && (op == "++" || op == "--") => {
                    // (A class's static property: the script's own)
                    if let Expr::Static(ty, name) = target.as_ref()
                        && self.class_of(ty).is_some()
                    {
                        let var = self.class_prop(ty, name);
                        return format!("global {var} = ${var} {} 1", &op[..1]);
                    }
                    return match self.target(target) {
                        Some(path) => format!("let {path} {} 1", if op == "++" { "+=" } else { "-=" }),
                        None => {
                            self.problem(format!("{op} on something other than a variable"));
                            String::new()
                        }
                    };
                }
                Element::Expr(Expr::Cast(ty, inner), r) if r.is_empty() && ty.eq_ignore_ascii_case("void") => {
                    if let Some(text) = self.statement_method(inner) {
                        return text;
                    }
                    let text = self.expr(inner).text;
                    return format!("{text} | ignore");
                }
                // (A method that gives a value, as a set's Add or a queue's Dequeue do, puts it out as a statement)
                Element::Expr(expr @ Expr::Invoke(target, method, _), r) if r.is_empty() && !self.gives_value(target, method) => {
                    if let Some(text) = self.statement_method(expr) {
                        return text;
                    }
                }
                _ => {}
            }
        }
        // ($list.Add($x) | Out-Null: the method changing its variable)
        if chain.rest.is_empty()
            && let [Element::Expr(expr @ Expr::Invoke(..), r), Element::Command(Command { call: Call::Name(name), args, .. })] = chain.first.elements.as_slice()
            && r.is_empty()
            && args.is_empty()
            && name.eq_ignore_ascii_case("Out-Null")
            && let Some(text) = self.statement_method(expr)
        {
            return text;
        }
        // ([Array]::Sort($a) and [Array]::Reverse($a): the array sorted or reversed where it is, for every variable
        // holding it; with StringComparer.Ordinal by the characters' codes alone)
        if let Some(Expr::StaticInvoke(ty, method, args)) = single_expr(chain)
            && dotnet::short_type(ty) == "array"
            && let Some(target) = args.first()
            && let Some(path) = self.target(target)
            && let Some(set) = self.var_set(target)
        {
            let ordinal = args.get(1).is_some_and(|a| matches!(a, Expr::Static(_, n) if n.eq_ignore_ascii_case("Ordinal")));
            match method.to_lowercase().as_str() {
                "sort" => return format!("{set} = (${path} | sort --keep-nulls{} | list)", if ordinal { " --ordinal" } else { "" }),
                "reverse" => return format!("{set} = (${path} | reverse | list)"),
                _ => {}
            }
        }
        // ($listener.Start(): a TcpListener on port 0 given a free port; Stop() lets it go)
        if let Some(Expr::Invoke(target, method, none)) = single_expr(chain)
            && none.is_empty()
            && let Some(path) = self.target(target)
        {
            match method.to_lowercase().as_str() {
                what @ ("start" | "stop" | "restart" | "reset") if self.kind_of(target) == Some(dotnet::Kind::Stopwatch) => return format!("stopwatch {what} ${path}"),
                "start" if self.kind_of(target) == Some(dotnet::Kind::Listener) => return format!("let {path}.LocalEndpoint = {{Port: (if ${path}.Port == 0 {{ free-port }} else {{ ${path}.Port }})}}"),
                "stop" if self.kind_of(target) == Some(dotnet::Kind::Listener) => return String::new(),
                "save" if self.kind_of(target) == Some(dotnet::Kind::Shortcut) => return format!("shortcut ${path}"),
                _ => {}
            }
        }
        // ($obj | Add-Member -NotePropertyName n -NotePropertyValue v: the field set on the variable)
        if chain.rest.is_empty()
            && let [Element::Expr(target @ (Expr::Var(_) | Expr::Member(..)), r), Element::Command(Command { call: Call::Name(name), args, .. })] = chain.first.elements.as_slice()
            && r.is_empty()
            && name.eq_ignore_ascii_case("Add-Member")
            && let Some(text) = self.add_member(target, args)
        {
            return text;
        }
        // (At a line's start `true` and `false` are commands: a value starting with one starts with a comparison
        // giving it instead, so `$true -and $false` puts out False)
        if let Some(expr) = single_expr(chain) {
            let text = self.expr(expr).text;
            return literal_bools_as_values(&text);
        }
        self.chain(chain)
    }

    /// `$list.Add(x)`, `$map.Add(k, v)`, `$queue.Enqueue(x)` and the like as statements.
    fn statement_method(&mut self, expr: &Expr) -> Option<String> {
        let Expr::Invoke(target, method, args) = expr else { return None };
        self.changing_method(target, method, args)
    }

    fn chain(&mut self, chain: &Chain) -> String {
        let mut text = self.pipeline(&chain.first);
        for (and, pipeline) in &chain.rest {
            text.push_str(if *and { " && " } else { " || " });
            text.push_str(&self.pipeline(pipeline));
        }
        text
    }

    fn pipeline(&mut self, pipeline: &Pipeline) -> String {
        // ($obj | Update-List -Property p -Add a: the list in the variable's field changed, the object going on)
        if let [Element::Expr(target @ (Expr::Var(_) | Expr::Member(..)), r), Element::Command(Command { call: Call::Name(name), args, .. }), ..] = pipeline.elements.as_slice()
            && r.is_empty()
            && name.eq_ignore_ascii_case("Update-List")
            && let Some(change) = self.update_list(target, args)
        {
            let mut rest = vec![pipeline.elements[0].clone()];
            rest.extend(pipeline.elements[2..].iter().cloned());
            let after = self.pipeline(&Pipeline { elements: rest });
            return format!("({change}; {after})");
        }
        let mut stages: Vec<String> = Vec::new();
        let outer_stop = std::mem::take(&mut self.stop_pipeline);
        let mut commands_before = false;
        let mut stop = false;
        for (i, element) in pipeline.elements.iter().enumerate() {
            match element {
                Element::Expr(expr, redirects) => {
                    if i > 0 {
                        self.problem("a value after '|'");
                        continue;
                    }
                    // (A map leading a pipeline or statement is a value, not a block: in parentheses; and so is true
                    // or false piped on, not the command of that name, and $null piped on is one null, as PowerShell
                    // pipes it, 2026-12-10: `$true | Should -Be $false` piped nothing)
                    let text = self.expr(expr).text;
                    let piped = pipeline.elements.len() > 1;
                    stages.push(match text.as_str() {
                        "null" if piped => "[null]".to_string(),
                        "true" | "false" if piped => Ex::atom(text).wrapped(),
                        _ if text.starts_with('{') => format!("({text})"),
                        _ => text,
                    });
                    for r in redirects {
                        let target = r.target.as_ref().map(|t| self.redirect_target(t)).unwrap_or_default();
                        match r.op.as_str() {
                            ">" | "1>" if target == "/dev/null" => stages.push("ignore".into()),
                            ">" | "1>" => stages.push(format!("save --format {target}")),
                            ">>" | "1>>" => stages.push(format!("save --format -a {target}")),
                            _ => {}
                        }
                    }
                }
                Element::Command(command) => {
                    let first = stages.is_empty() && i == 0;
                    self.piped_on = i + 1 < pipeline.elements.len();
                    self.first_stage = first;
                    if let Some(more) = self.command(command, first) {
                        stages.extend(more);
                    }
                    // (Stopping the whole pipeline at a failure is -ErrorAction Stop only when no command before it can
                    // fail: an earlier command's errors don't stop PowerShell's)
                    if std::mem::take(&mut self.stop_pipeline) {
                        if commands_before {
                            self.problem("-ErrorAction Stop on a command after another command and '|'");
                        }
                        stop = true;
                    }
                    commands_before = true;
                    // (A list given on is its items, one by one: the stages so far as a value, which a pipeline
                    // goes through item by item)
                    if std::mem::take(&mut self.enumerate) && self.piped_on && !stages.is_empty() {
                        stages = vec![format!("({})", stages.join(" | "))];
                    }
                }
            }
        }
        self.stop_pipeline = outer_stop;
        if stop && !stages.is_empty() {
            return format!("with-stop {{ {} }}", stages.join(" | "));
        }
        stages.join(" | ")
    }

    fn redirect_target(&mut self, target: &Expr) -> String {
        match target {
            Expr::Var(v) if v.name.eq_ignore_ascii_case("null") => "/dev/null".into(),
            other => self.word(other),
        }
    }

    fn redirects(&mut self, redirects: &[Redirect]) -> String {
        let mut text = String::new();
        for r in redirects {
            let target = r.target.as_ref().map(|t| self.redirect_target(t));
            let part = match (r.op.as_str(), target) {
                ("2>&1" | "*>&1", _) => "2>&1".to_string(),
                ("1>&2", _) => {
                    self.problem("1>&2");
                    continue;
                }
                (op, _) if op.ends_with("&1") => continue,
                ("*>", Some(t)) => format!("&> {t}"),
                ("*>>", Some(t)) => format!("&>> {t}"),
                (op @ ("3>" | "4>" | "5>" | "6>" | "3>>" | "4>>" | "5>>" | "6>>"), Some(t)) => {
                    if t != "/dev/null" {
                        self.problem(format!("redirecting stream {}", &op[..1]));
                    }
                    continue;
                }
                ("1>" | ">", Some(t)) => format!("> {t}"),
                ("1>>" | ">>", Some(t)) => format!(">> {t}"),
                (op, t) => format!("{op} {}", t.unwrap_or_default()),
            };
            text.push(' ');
            text.push_str(&part);
        }
        text
    }

    // Commands

    /// Binds a cmdlet's arguments to its parameters (by any unique start of their names, in any case), saying
    /// which it doesn't know.
    fn bind(&mut self, cmdlet: &str, args: &[Arg], specs: &[Spec], positional: &[&'static str]) -> Bound {
        let mut bound = Bound { named: HashMap::new(), rest: Vec::new(), rest_read: Rc::new(std::cell::Cell::new(false)), quiet: false };
        let mut values = Vec::new();
        let mut unknown = false;
        let mut i = 0;
        while i < args.len() {
            match &args[i] {
                Arg::Value(Expr::Splat(name)) => self.problem(format!("splatting (@{name}) to {cmdlet}")),
                Arg::Value(v) => values.push(v.clone()),
                Arg::Param(name, attached) => {
                    let lower = name.to_lowercase();
                    let common = ["erroraction", "ea", "warningaction", "wa", "informationaction", "infa", "verbose", "debug", "confirm", "whatif", "encoding"];
                    // (A cmdlet's own parameter comes first: -Verb is Start-Process's, not a start of -Verbose)
                    let own = specs.iter().any(|s| s.names.iter().any(|n| n.to_lowercase().starts_with(&lower)));
                    // (A cmdlet's own parameter named as a common one is its own: Format-Hex's -Encoding)
                    let named_own = specs.iter().any(|s| s.names.iter().any(|n| n.eq_ignore_ascii_case(&lower)));
                    if let Some(c) = common.iter().find(|c| !named_own && (**c == lower || (!own && lower.len() > 2 && c.starts_with(&lower)))) {
                        let takes = matches!(*c, "erroraction" | "ea" | "warningaction" | "wa" | "informationaction" | "infa" | "encoding");
                        let value = if takes && attached.is_none() {
                            i += 1;
                            match args.get(i) {
                                Some(Arg::Value(v)) => Some(v.clone()),
                                _ => None,
                            }
                        } else {
                            attached.clone()
                        };
                        if matches!(*c, "erroraction" | "ea") {
                            let text = value.as_ref().and_then(literal_text).map(|t| error_action(&t));
                            bound.quiet = matches!(text.as_deref(), Some("silentlycontinue" | "ignore"));
                            if text.as_deref() == Some("stop") {
                                self.stop_command = true;
                            }
                        }
                        // (Asking first isn't done here: run without asking, it deleted what no one said yes to)
                        if *c == "confirm" && attached.as_ref().and_then(|v| self.switch_value(v)) != Some(false) {
                            self.problem(format!("{cmdlet} -Confirm"));
                        }
                        if *c == "whatif" {
                            match (attached, value.as_ref().map(|v| self.switch_value(v))) {
                                (None, _) | (_, Some(Some(true))) => self.whatif = Some("true".into()),
                                (_, Some(Some(false))) => {}
                                (Some(v), _) => {
                                    let cond = self.expr(v).wrapped();
                                    self.whatif = Some(format!("(bool {cond})"));
                                }
                            }
                        }
                        i += 1;
                        continue;
                    }
                    let found: Vec<&Spec> = specs
                        .iter()
                        .filter(|s| s.names.iter().any(|n| n.to_lowercase() == lower))
                        .chain(specs.iter().filter(|s| s.names.iter().any(|n| n.to_lowercase().starts_with(&lower))))
                        .take(1)
                        .collect();
                    let Some(spec) = found.first() else {
                        self.problem(format!("{cmdlet}'s -{name}"));
                        // (Its value, if it takes one, would be read as an argument no parameter takes: it's said once)
                        unknown = true;
                        i += 1;
                        continue;
                    };
                    let key = spec.names[0];
                    if spec.switch {
                        match attached.as_ref().map(|v| self.switch_value(v)) {
                            Some(Some(false)) => {}
                            // (Get-ChildItem's switches set by a value become flags set by it)
                            Some(None) if cmdlet == "Get-ChildItem" && matches!(key, "File" | "Directory" | "Recurse" | "Force") => {
                                bound.named.insert(key, attached.clone());
                            }
                            Some(None) => self.problem(format!("{cmdlet} -{name}: set by a value")),
                            _ => {
                                bound.named.insert(key, None);
                            }
                        }
                    } else {
                        let value = match attached {
                            Some(v) => Some(v.clone()),
                            None => {
                                i += 1;
                                match args.get(i) {
                                    Some(Arg::Value(v)) => Some(v.clone()),
                                    _ => {
                                        self.problem(format!("{cmdlet} -{name} without a value"));
                                        None
                                    }
                                }
                            }
                        };
                        bound.named.insert(key, value);
                    }
                }
            }
            i += 1;
        }
        let mut values = values.into_iter();
        for name in positional {
            // (With -LiteralPath, the cmdlet has no -Path: the next value is the next parameter's. Taken as the path, it
            // named another file, which was written or emptied)
            if bound.named.contains_key(name) || (matches!(*name, "Path" | "FilePath") && bound.named.contains_key("LiteralPath")) {
                continue;
            }
            match values.next() {
                Some(v) => {
                    bound.named.insert(name, Some(v));
                }
                None => break,
            }
        }
        bound.rest = values.collect();
        if let Some(first) = bound.rest.first().filter(|_| !unknown) {
            let what = literal_text(first).unwrap_or_else(|| String::from("a value"));
            self.leftovers.push((bound.rest_read.clone(), self.line, format!("{cmdlet} given an argument no parameter takes ({what})")));
        }
        bound
    }

    /// A switch's `:$true` or `:$false`, when written as one.
    fn switch_value(&self, value: &Expr) -> Option<bool> {
        match value {
            Expr::Var(v) if v.name.eq_ignore_ascii_case("true") => Some(true),
            Expr::Var(v) if v.name.eq_ignore_ascii_case("false") => Some(false),
            Expr::Int(n) => Some(*n != 0),
            _ => None,
        }
    }

    /// A command as Proxy Terminal's pipeline stages (none when it only shapes output, as Format-Table does).
    fn command(&mut self, command: &Command, first: bool) -> Option<Vec<String>> {
        let redirects = self.redirects(&command.redirects);
        let name = match &command.call {
            Call::Name(name) => name.clone(),
            Call::Amp(expr) => {
                if let Some(path) = literal_text(expr)
                    && bare_safe(&path)
                {
                    return Some(vec![{ self.verbatim = command.verbatim.clone(); self.named_command(&path, &command.args, &redirects) }]);
                }
                // (`& { }` runs the block in a scope of its own, its arguments bound to its parameters: as a function)
                if let Expr::ScriptBlock(block) = expr {
                    let (params, body) = block_params(block);
                    if params.is_empty() && command.args.is_empty() && !reads_args(&body) && !sets_variables(&body) {
                        let body = self.braces(block);
                        return Some(vec![format!("run {body}{redirects}")]);
                    }
                    let function = self.block_function(&params, &body);
                    let args = self.native_args(&command.args, true);
                    return Some(vec![format!("run {function}{args}{redirects}")]);
                }
                let what = self.word(expr);
                let args = self.native_args(&command.args, true);
                return Some(vec![format!("run {what}{args}{redirects}")]);
            }
            Call::Dot(expr) => {
                if let Expr::ScriptBlock(block) = expr {
                    let body = self.braces(block);
                    return Some(vec![format!("run {body}{redirects}")]);
                }
                self.sourced.extend(written_path(expr));
                let what = self.word(expr);
                let args = self.native_args(&command.args, true);
                return Some(vec![format!("source {what}{args}{redirects}")]);
            }
        };
        let lower = name.to_lowercase();
        self.whatif = None;
        self.stop_command = false;
        // (A function the script defines comes first, even named as a cmdlet is)
        if self.functions.contains_key(&lower) {
            return Some(vec![{ self.verbatim = command.verbatim.clone(); self.named_command(&name, &command.args, &redirects) }]);
        }
        // (An alias the script made is the command it names)
        if let Some(target) = self.aliases.remove(&lower) {
            let named = Command { call: Call::Name(target.clone()), args: command.args.clone(), redirects: command.redirects.clone(), verbatim: command.verbatim.clone() };
            let stages = self.command(&named, first);
            self.aliases.insert(lower, target);
            return stages;
        }
        // (A path cmdlet given no path after '|' takes each item piped to it as its path, as PowerShell binds it)
        if !first
            && PIPED_PATH_CMDLETS.contains(&lower.as_str())
            && !gives_path(&command.args)
        {
            // (Run for each item as a command of its own, with the item as its path: its -WhatIf and -ErrorAction Stop
            // as they are for one)
            let mut args = vec![Arg::Value(Expr::Var(Var { name: "_".into(), scope: None }))];
            args.extend(command.args.iter().cloned());
            let each = Command { call: command.call.clone(), args, redirects: command.redirects.clone(), verbatim: command.verbatim.clone() };
            let it = std::mem::replace(&mut self.it, true);
            let first_stage = std::mem::replace(&mut self.first_stage, true);
            let piped_on = std::mem::replace(&mut self.piped_on, false);
            let stages = self.command(&each, true);
            self.it = it;
            self.first_stage = first_stage;
            self.piped_on = piped_on;
            return Some(match stages {
                Some(list) if !list.is_empty() => vec![format!("each {{ {} }}", list.join(" | "))],
                other => other.unwrap_or_default(),
            });
        }
        if let Some(mut stages) = self.cmdlet(&lower, &command.args, &redirects) {
            // (-ErrorAction Stop: its failure stops the script, where a catch takes it; after '|', the pipeline it's in
            // is run so, 2026-12-10: it was dropped there)
            let stop = std::mem::take(&mut self.stop_command);
            if stop
                && first
                && let Some(list) = stages.as_mut()
                && !list.is_empty()
            {
                *list = vec![format!("with-stop {{ {} }}", list.join(" | "))];
            } else if stop && !first {
                self.stop_pipeline = true;
            }
            // (-WhatIf set by a value: the command described instead of run when it holds, as PowerShell does)
            if let Some(cond) = self.whatif.take() {
                let target = command.args.iter().find_map(|a| match a {
                    Arg::Value(v) => Some(v.clone()),
                    Arg::Param(p, Some(v)) if !p.eq_ignore_ascii_case("whatif") => Some(v.clone()),
                    _ => None,
                });
                let target = target.map(|t| format!(" + \" on \" + (str {})", self.word(&t))).unwrap_or_default();
                let stages = stages.unwrap_or_default();
                if !first || stages.len() != 1 {
                    self.problem(format!("{name} -WhatIf set by a value, after '|'"));
                    return Some(stages);
                }
                let describe = format!("print (\"What if: {name}\"{target})");
                return Some(vec![if cond == "true" { describe } else { format!("if {cond} {{ {describe} }} else {{ {} }}", stages[0]) }]);
            }
            return stages;
        }
        Some(vec![{ self.verbatim = command.verbatim.clone(); self.named_command(&name, &command.args, &redirects) }])
    }

    /// A function, script or program by name.
    fn named_command(&mut self, name: &str, args: &[Arg], redirects: &str) -> String {
        // (Taken first, so a command written inside an argument doesn't see this one's)
        let verbatim = std::mem::take(&mut self.verbatim);
        let lower = name.to_lowercase();
        if let Some(info) = self.functions.get(&lower).cloned() {
            let args = self.function_args(args, &info);
            return format!("{}{args}{redirects}", info.name);
        }
        if lower.ends_with(".ps1") {
            self.scripts.push(name.to_string());
            let args = self.native_args(args, true);
            return format!("{}{args}{redirects}", self.name_word(name));
        }
        if matches!(lower.as_str(), "pwsh" | "pwsh.exe" | "powershell" | "powershell.exe") {
            return self.pwsh(args, redirects);
        }
        // (PowerShell's own cmdlets Proxy Terminal hasn't are refused, written in any case, as PowerShell runs its
        // cmdlet before a program of that name: update-help was run as a program, 2026-12-10; others named as cmdlets
        // are a module's or the host's, called by name when the script runs, as PowerShell finds them then)
        if super::cmdlets::is_powershells(&lower) {
            self.problem(format!("the cmdlet {name}"));
            return String::new();
        }
        // (A module's or the host's command is PowerShell's, given numbers as numbers; a program is given words)
        let args = if is_cmdlet_name(name) { self.native_args(args, true) } else { self.program_args(args, &verbatim) };
        let forced = if BUILTIN_NAMES.contains(&lower.as_str()) { "^" } else { "" };
        // (After ^ a name is a program's whatever it is, so true and false are written as they are: quoted, `^run
        // "false"` ran a program named run)
        let word = if forced.is_empty() || !bare_safe_after_caret(name) { self.name_word(name) } else { name.to_string() };
        format!("{forced}{word}{args}{redirects}")
    }

    fn name_word(&mut self, name: &str) -> String {
        if bare_safe(name) { name.to_string() } else { format!("run {}", quote(name)) }
    }

    /// `pwsh -File script.ps1 args`: the script, run here as a process of its own runs it (`run-own`): an error that
    /// ends it is said and gives exit code 1, and what ran it goes on.
    fn pwsh(&mut self, args: &[Arg], redirects: &str) -> String {
        let mut i = 0;
        while i < args.len() {
            match &args[i] {
                Arg::Param(name, _) => match name.to_lowercase().as_str() {
                    "noprofile" | "noninteractive" | "nologo" | "noexit" | "file" | "f" => i += 1,
                    "executionpolicy" | "ep" => i += 2,
                    "command" | "c" | "encodedcommand" | "e" => {
                        self.problem("pwsh -Command");
                        return String::new();
                    }
                    _ => {
                        self.problem(format!("pwsh -{name}"));
                        return String::new();
                    }
                },
                Arg::Value(v) => {
                    let Some(script) = literal_text(v) else {
                        let what = self.word(v);
                        let args = self.native_args(&args[i + 1..], true);
                        return format!("run-own {what}{args}{redirects}");
                    };
                    if !script.to_lowercase().ends_with(".ps1") {
                        self.problem("pwsh running something other than a .ps1 script");
                        return String::new();
                    }
                    self.scripts.push(script.clone());
                    let args = self.native_args(&args[i + 1..], true);
                    let word = if bare_safe(&script) { script } else { quote(&script) };
                    return format!("run-own {word}{args}{redirects}");
                }
            }
        }
        self.problem("pwsh without a script");
        String::new()
    }

    /// Arguments as a program (or script) is given them: `-name` as written, values as words (numbers kept as
    /// numbers when `values`, for a script, block or PowerShell command).
    fn native_args(&mut self, args: &[Arg], values: bool) -> String {
        let mut text = String::new();
        for arg in args {
            text.push(' ');
            // (A list splatted to a program or script is its words, as a list variable is in Proxy Terminal)
            if let Arg::Value(Expr::Splat(name)) = arg {
                text.push_str(&format!("(splat ${})", self.var_name(name)));
                continue;
            }
            match arg {
                Arg::Param(name, None) => text.push_str(&format!("-{name}")),
                // (-name:value is one argument, as PowerShell gives a program it: lsof's -sTCP:LISTEN)
                // (A program is given True or False as PowerShell gives it them, and a list written out as its text)
                Arg::Param(name, Some(Expr::Array(items))) if items.iter().all(|item| literal_text(item).is_some()) => {
                    let items: Vec<String> = items.iter().filter_map(literal_text).collect();
                    text.push_str(&quote(&format!("-{name}:{}", items.join(","))));
                }
                // (Any other value is joined to the name as the program starts: a list gives one for each item)
                Arg::Param(name, Some(value)) if !values && literal_bool(value).is_none() && literal_text(value).is_none() => {
                    text.push_str(&format!("-{name}: {}", self.value_word(value)));
                }
                // (What takes it isn't known until it runs: a function or script is given the value itself, its
                // switch set by it, and a program `-name:value`, as a hashtable's are)
                Arg::Param(name, Some(value)) if values && (literal_bool(value).is_some() || literal_text(value).is_none_or(|text| !bare_safe(&text) && !text.is_empty()) || number_like(&self.word(value))) => {
                    text.push_str(&format!("(splat {{{}: {}}})", quote(name), self.expr(value).wrapped()));
                }
                Arg::Param(name, Some(value)) => match (literal_bool(value), literal_text(value)) {
                    (Some(b), _) => text.push_str(&format!("-{name}:{}", if b { "True" } else { "False" })),
                    (None, Some(v)) if v.is_empty() && values => text.push_str(&format!("-{name} \"\"")),
                    (None, Some(v)) if bare_safe(&v) => text.push_str(&format!("-{name}:{v}")),
                    (None, Some(v)) => text.push_str(&quote(&format!("-{name}:{v}"))),
                    (None, None) => unreachable!("given above"),
                },
                Arg::Value(v) if values => text.push_str(&self.value_word(v)),
                Arg::Value(v) => text.push_str(&self.word(v)),
            }
        }
        text
    }

    /// Arguments as a program is given them (`native_args`), but values joined by commas (`verbatim`, by place) as
    /// they were written, which is what PowerShell gives a program: `--reporter=list,json` one argument, not two, and
    /// `$a,$b` as it is, not read. Text with spaces in it (`a, b`) is its words, one argument each.
    fn program_args(&mut self, args: &[Arg], verbatim: &[(usize, String)]) -> String {
        let mut text = String::new();
        for (at, arg) in args.iter().enumerate() {
            match verbatim.iter().find(|(i, _)| *i == at) {
                Some((_, written)) => {
                    for word in written.split_whitespace() {
                        text.push(' ');
                        // (A bare `-name:` would take the word after it as its own)
                        text.push_str(&if bare_safe(word) && !word.ends_with(':') { word.to_string() } else { quote(word) });
                    }
                }
                None => text.push_str(&self.native_args(std::slice::from_ref(arg), false)),
            }
        }
        text
    }

    fn function_args(&mut self, args: &[Arg], info: &FnInfo) -> String {
        let mut text = String::new();
        // (A variable given to a parameter the function changes is passed by reference, so the change is seen here,
        // as PowerShell's objects are shared)
        let by_ref = |s: &mut Self, at: Option<usize>, v: &Expr| -> String {
            match (at.map(|i| info.by_ref.get(i).copied().unwrap_or(false)), v) {
                (Some(true), Expr::Var(var)) if var.scope.is_none() && !matches!(var.name.to_lowercase().as_str(), "_" | "psitem" | "null" | "true" | "false") => {
                    format!("(ref-make {})", quote(&s.var_name(&var.name)))
                }
                _ => s.value_word(v),
            }
        };
        let mut named: Vec<usize> = Vec::new();
        let mut i = 0;
        while i < args.len() {
            if let Arg::Param(name, _) = &args[i]
                && let Some(at) = info.params.named(name)
            {
                named.push(at);
            }
            i += 1;
        }
        let mut positional = info.params.places().into_iter().filter(|i| !named.contains(i));
        let mut i = 0;
        while i < args.len() {
            text.push(' ');
            match &args[i] {
                Arg::Param(name, value) => {
                    let known = info.params.named(name);
                    // (A name no parameter has goes to $args as its text, `-name:` when written with its value, as
                    // PowerShell gives a function's arguments)
                    let Some(at) = known else {
                        match value {
                            Some(v) => {
                                let v = self.value_word(v);
                                text.push_str(&format!("-{name}: {v}"));
                            }
                            None => text.push_str(&format!("-{name}")),
                        }
                        i += 1;
                        continue;
                    };
                    let param = &info.params[at];
                    let pname = self.var_name(&param.name);
                    match value {
                        // (A switch set by a value: on when the value is true)
                        Some(v) if param.switch => match self.switch_value(v) {
                            Some(b) => text.push_str(&format!("--{pname}:{b}")),
                            None => {
                                let on = self.expr(v).arg();
                                text.push_str(&format!("(\"--{pname}:\" + (str (bool {on})))"));
                            }
                        },
                        Some(v) => text.push_str(&format!("--{pname} {}", by_ref(self, Some(at), v))),
                        None if param.switch => text.push_str(&format!("--{pname}")),
                        None => {
                            // (-Name value: the value is the next argument)
                            text.push_str(&format!("--{pname}"));
                            if let Some(Arg::Value(v)) = args.get(i + 1) {
                                text.push(' ');
                                text.push_str(&by_ref(self, Some(at), v));
                                i += 1;
                            }
                        }
                    }
                }
                Arg::Value(v) => {
                    let at = positional.next();
                    // (`--name` is a value in PowerShell, though a parameter has that name)
                    match literal_text(v) {
                        Some(dashed) if dashed.starts_with('-') && !number_like(&dashed) => text.push_str(&quote(&dashed)),
                        _ => text.push_str(&by_ref(self, at, v)),
                    }
                }
            }
            i += 1;
        }
        text
    }

    /// The words of a Unix-style command (`ls -la`, `rm -rf x`) written in PowerShell, which runs the program of
    /// that name on Linux and macOS: Proxy Terminal's command of the same name takes them.
    fn unix_style(args: &[Arg]) -> bool {
        args.iter().all(|a| match a {
            Arg::Param(name, None) => name.len() <= 3 && name.chars().all(|c| c.is_ascii_lowercase()),
            Arg::Param(_, Some(_)) => false,
            Arg::Value(_) => true,
        })
    }

    /// A cmdlet (or alias) as stages; none when it isn't one, Some(None) when it adds no stage.
    fn cmdlet(&mut self, lower: &str, args: &[Arg], redirects: &str) -> Option<Option<Vec<String>>> {
        #[cfg(feature = "pester")]
        if let Some(stages) = self.pester(lower, args, redirects) {
            return Some(stages);
        }
        let unix = Self::unix_style(args) && args.iter().any(|a| matches!(a, Arg::Param(..)));
        let one = |text: String| Some(Some(vec![text]));
        let quiet = |b: &Bound| if b.quiet { " 2> /dev/null" } else { "" };
        match lower {
            "ls" | "cat" | "rm" | "cp" | "mv" | "mkdir" | "sort" | "sleep" | "touch" if unix || (args.is_empty() && matches!(lower, "ls" | "sort")) => {
                let args = self.native_args(args, false);
                one(format!("{lower}{args}{redirects}"))
            }
            "set-location" | "cd" | "sl" | "chdir" => {
                let b = self.bind("Set-Location", args, &[p(&["Path", "LiteralPath", "PSPath"])], &["Path"]);
                let path = b.get("Path").map(|e| format!(" {}", self.word(e))).unwrap_or_default();
                one(format!("cd{path}{}{redirects}", quiet(&b)))
            }
            "push-location" | "pushd" => {
                let b = self.bind("Push-Location", args, &[p(&["Path", "LiteralPath"]), p(&["StackName"])], &["Path"]);
                let path = b.get("Path").map(|e| self.word(e)).unwrap_or_else(|| ".".into());
                one(format!("pushd {path}{}{redirects}", quiet(&b)))
            }
            "pop-location" | "popd" => {
                let b = self.bind("Pop-Location", args, &[p(&["StackName"])], &[]);
                one(format!("popd{}{redirects}", quiet(&b)))
            }
            // (PowerShell's PathInfo, shown as a table of its Path and written as its path in text)
            "get-location" | "pwd" | "gl" => one(format!("pwd --ps{redirects}")),
            "write-host" => {
                let b = self.bind(
                    "Write-Host",
                    args,
                    &[p(&["Object"]), p(&["ForegroundColor"]), p(&["BackgroundColor"]), sw(&["NoNewline"]), p(&["Separator"])],
                    &["Object"],
                );
                let mut text = String::from("print");
                if let Some(color) = b.get("ForegroundColor") {
                    let color = literal_text(color).map(|c| field_word(&c.to_lowercase())).unwrap_or_else(|| self.word(color));
                    text.push_str(&format!(" -c {color}"));
                }
                if let Some(color) = b.get("BackgroundColor") {
                    let color = literal_text(color).map(|c| field_word(&c.to_lowercase())).unwrap_or_else(|| self.word(color));
                    text.push_str(&format!(" -b {color}"));
                }
                if b.has("NoNewline") {
                    text.push_str(" -n");
                }
                if b.has("Separator") {
                    self.problem("Write-Host -Separator");
                }
                for value in b.get("Object").into_iter().chain(b.rest().iter()).cloned().collect::<Vec<_>>() {
                    text.push(' ');
                    text.push_str(&self.text_word(&value));
                }
                one(format!("{text}{redirects}"))
            }
            "write-output" | "echo" | "write" => {
                let b = self.bind("Write-Output", args, &[p(&["InputObject"]), sw(&["NoEnumerate"])], &["InputObject"]);
                let values: Vec<Expr> = b.get("InputObject").into_iter().chain(b.rest().iter()).cloned().collect();
                // (One value starting a pipeline is put out as itself, a list as its items, as Write-Output
                // gives them, unless -NoEnumerate)
                if let [value] = values.as_slice()
                    && self.first_stage
                    && redirects.is_empty()
                    && !b.has("NoEnumerate")
                {
                    return one(self.expr(value).wrapped());
                }
                let text = match values.as_slice() {
                    [] => "echo".to_string(),
                    [one] => format!("echo {}", self.value_word(one)),
                    many => format!("echo ([{}])", many.iter().map(|v| self.expr(v).text).collect::<Vec<_>>().join(", ")),
                };
                one(format!("{text}{redirects}"))
            }
            "write-warning" => {
                let b = self.bind("Write-Warning", args, &[p(&["Message"])], &["Message"]);
                let message = b.get("Message").map(|m| self.expr(m).wrapped()).unwrap_or_else(|| "\"\"".into());
                // (On the output, as `pwsh -File` writes a warning, not on errors)
                one(format!("print --warning {message}{redirects}"))
            }
            "write-error" => {
                let b = self.bind("Write-Error", args, &[p(&["Message"]), p(&["Category"]), p(&["ErrorId"])], &["Message"]);
                let message = b.get("Message").map(|m| self.text_word(m)).unwrap_or_else(|| "\"\"".into());
                // (A failure of its own: it stops the script when $ErrorActionPreference is Stop, as Write-Error does)
                one(format!("error {message}{}{redirects}", quiet(&b)))
            }
            "write-verbose" | "write-debug" | "write-progress" | "set-strictmode" | "out-default" | "format-wide" => Some(None),
            // (Laid out as PowerShell lays out a table or list it was given all of)
            "format-table" | "ft" | "format-list" | "fl" => {
                let list = matches!(lower, "format-list" | "fl");
                let b = self.bind(
                    if list { "Format-List" } else { "Format-Table" },
                    args,
                    &[p(&["Property"]), sw(&["AutoSize"]), sw(&["HideTableHeaders"]), sw(&["Wrap"]), p(&["InputObject"]), p(&["GroupBy"]), sw(&["Force"])],
                    &["Property"],
                );
                if b.has("GroupBy") {
                    self.problem(format!("{} -GroupBy", if list { "Format-List" } else { "Format-Table" }));
                }
                let mut text = String::from(if list { "format-table --list" } else { "format-table" });
                if let Some(property) = b.get("Property").cloned() {
                    // (A property named by a block or a calculated one isn't a name)
                    if matches!(property, Expr::ScriptBlock(_) | Expr::Hash { .. }) || matches!(&property, Expr::Array(items) if items.iter().any(|i| matches!(i, Expr::ScriptBlock(_) | Expr::Hash { .. }))) {
                        self.problem("a calculated property given to Format-Table or Format-List");
                    }
                    text.push_str(&format!(" --property {}", self.word(&property)));
                }
                if b.has("HideTableHeaders") {
                    text.push_str(" --hide-headers");
                }
                if let Some(value) = b.get("InputObject").cloned() {
                    text.push_str(&format!(" {}", self.word(&value)));
                }
                one(format!("{text}{redirects}"))
            }
            "write-information" => {
                // (Information is shown only when asked for, with -InformationAction Continue: PowerShell's
                // $InformationPreference keeps it quiet)
                let shown = args.windows(2).any(|pair| match pair {
                    [Arg::Param(name, None), Arg::Value(value)] => {
                        matches!(name.to_lowercase().as_str(), "informationaction" | "infa") && literal_text(value).is_some_and(|v| v.eq_ignore_ascii_case("continue"))
                    }
                    _ => false,
                }) || args.iter().any(|a| matches!(a, Arg::Param(name, Some(value)) if matches!(name.to_lowercase().as_str(), "informationaction" | "infa") && literal_text(value).is_some_and(|v| v.eq_ignore_ascii_case("continue"))));
                let b = self.bind("Write-Information", args, &[p(&["MessageData"]), p(&["Tags"])], &["MessageData"]);
                if !shown {
                    return Some(None);
                }
                let message = b.get("MessageData").map(|m| self.text_word(m)).unwrap_or_default();
                one(format!("print {message}{redirects}"))
            }
            "get-content" | "gc" | "cat" | "type" => {
                let b = self.bind(
                    "Get-Content",
                    args,
                    &[p(&["Path", "FullName"]), p(&["LiteralPath", "PSPath"]), sw(&["Raw"]), p(&["TotalCount", "Head", "First"]), p(&["Tail", "Last"]), p(&["ReadCount"]), p(&["Delimiter"])],
                    &["Path"],
                );
                let mut text = String::from("cat");
                if !b.has("Raw") {
                    text.push_str(" --lines");
                }
                if let Some(n) = b.get("TotalCount") {
                    text.push_str(&format!(" --head {}", self.word(n)));
                }
                if let Some(n) = b.get("Tail") {
                    text.push_str(&format!(" --tail {}", self.word(n)));
                }
                if b.has("Delimiter") {
                    self.problem("Get-Content -Delimiter");
                }
                // (-ReadCount 0 gives all the lines as one list, and n > 1 lists of n: the same only when kept whole)
                match b.get("ReadCount").map(|n| literal_text(n).unwrap_or_default()).as_deref() {
                    None | Some("1") => {}
                    Some("0") if !self.piped_on => {}
                    Some(_) => self.problem("Get-Content -ReadCount other than 1, or 0 when not piped on"),
                }
                let path = match (b.get("Path"), b.get("LiteralPath")) {
                    (Some(p), _) => self.path_word(p, true),
                    (None, Some(p)) => self.path_word(p, false),
                    _ => String::new(),
                };
                one(format!("{text} {path}{}{redirects}", quiet(&b)).replace("  ", " ").trim_end().to_string())
            }
            "set-content" | "add-content" | "out-file" | "sc" | "ac" => {
                let file_param: &'static [&'static str] = if lower == "out-file" { &["FilePath", "Path"] } else { &["Path"] };
                let b = self.bind(
                    "Set-Content",
                    args,
                    &[p(file_param), p(&["LiteralPath"]), p(&["Value", "InputObject"]), sw(&["NoNewline"]), sw(&["Append"]), sw(&["Force"]), p(&["Width"])],
                    &[file_param[0], "Value"],
                );
                let mut text = String::from(if lower == "out-file" { "save --format" } else { "save" });
                if lower.starts_with("add") || lower == "ac" || b.has("Append") {
                    text.push_str(" -a");
                }
                if b.has("NoNewline") {
                    text.push_str(" -n");
                }
                let path = b.get(file_param[0]).or_else(|| b.get("LiteralPath")).cloned();
                let Some(path) = path else {
                    self.problem(format!("{lower} without a path"));
                    return Some(None);
                };
                text.push(' ');
                text.push_str(&self.word(&path));
                if let Some(value) = b.get("Value").cloned() {
                    text.push(' ');
                    text.push_str(&self.text_word(&value));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "join-path" => {
                let b = self.bind("Join-Path", args, &[p(&["Path"]), p(&["ChildPath"]), p(&["AdditionalChildPath"]), sw(&["Resolve"])], &["Path", "ChildPath"]);
                if b.has("Resolve") {
                    self.problem("Join-Path -Resolve");
                }
                let mut parts: Vec<Expr> = ["Path", "ChildPath", "AdditionalChildPath"].iter().filter_map(|k| b.get(k).cloned()).collect();
                parts.extend(b.rest().iter().cloned());
                let words: Vec<String> = parts.iter().map(|e| self.text_word(e)).collect();
                one(format!("join-path --ps {}{redirects}", words.join(" ")))
            }
            "split-path" => {
                let b = self.bind(
                    "Split-Path",
                    args,
                    &[p(&["Path"]), p(&["LiteralPath"]), sw(&["Parent"]), sw(&["Leaf"]), sw(&["LeafBase"]), sw(&["Extension"]), sw(&["Qualifier"]), sw(&["NoQualifier"]), sw(&["Resolve"]), sw(&["IsAbsolute"])],
                    &["Path"],
                );
                for unsupported in ["Qualifier", "NoQualifier", "Resolve", "IsAbsolute"] {
                    if b.has(unsupported) {
                        self.problem(format!("Split-Path -{unsupported}"));
                    }
                }
                let path = b.get("Path").or_else(|| b.get("LiteralPath")).cloned();
                let path = path.map(|e| self.text_word(&e)).unwrap_or_default();
                let command = if b.has("Leaf") {
                    "basename"
                } else if b.has("LeafBase") {
                    "basename --stem"
                } else if b.has("Extension") {
                    "basename --ext"
                } else {
                    "dirname --ps"
                };
                one(format!("{command} {path}{redirects}"))
            }
            "test-path" => {
                let b = self.bind("Test-Path", args, &[p(&["Path"]), p(&["LiteralPath", "PSPath"]), p(&["PathType", "Type"]), sw(&["IsValid"]), p(&["Filter"])], &["Path"]);
                if b.has("IsValid") || b.has("Filter") {
                    self.problem("Test-Path -IsValid or -Filter");
                }
                let kind = match b.get("PathType").map(|t| literal_text(t).map(|t| t.to_lowercase())) {
                    Some(Some(t)) if t == "leaf" => " --file",
                    Some(Some(t)) if t == "container" => " --dir",
                    Some(Some(t)) if t == "any" => "",
                    None => "",
                    Some(_) => {
                        self.problem("Test-Path -PathType other than Leaf, Container or Any written as it is");
                        ""
                    }
                };
                let path = match (b.get("Path").cloned(), b.get("LiteralPath").cloned()) {
                    (Some(p), _) => self.path_word(&p, true),
                    (None, Some(p)) => self.path_word(&p, false),
                    _ => "\"\"".into(),
                };
                one(format!("exists{kind} {path}{redirects}"))
            }
            "resolve-path" | "rvpa" => {
                let b = self.bind("Resolve-Path", args, &[p(&["Path"]), p(&["LiteralPath"]), sw(&["Relative"])], &["Path"]);
                if b.has("Relative") {
                    self.problem("Resolve-Path -Relative");
                }
                // (-Path's wildcards match files, -LiteralPath's are its name, 2026-12-10: both were names)
                let path = match (b.get("Path").cloned(), b.get("LiteralPath").cloned()) {
                    (Some(p), _) => self.path_word(&p, true),
                    (None, Some(p)) => self.path_word(&p, false),
                    _ => String::new(),
                };
                one(format!("realpath {path}{}{redirects}", quiet(&b)))
            }
            "get-childitem" | "gci" | "dir" | "ls" => {
                let b = self.bind(
                    "Get-ChildItem",
                    args,
                    &[p(&["Path"]), p(&["LiteralPath", "PSPath"]), p(&["Filter"]), sw(&["Recurse", "s"]), p(&["Depth"]), sw(&["Directory", "ad", "d"]), sw(&["File", "af"]), sw(&["Force"]), sw(&["Name"]), p(&["Include"]), p(&["Exclude"]), sw(&["Hidden", "ah", "h"]), p(&["Attributes"]), sw(&["FollowSymlink"])],
                    &["Path", "Filter"],
                );
                // (A path with a wildcard is the items it matches, not what folders among them hold)
                let pattern = b.get("Path").or_else(|| b.rest().first()).cloned().filter(|p| literal_text(p).is_some_and(|t| t.contains(['*', '?'])));
                if let Some(pattern) = pattern
                    && !b.has("Recurse")
                    && !b.has("Depth")
                    && !b.has("Attributes")
                    && !b.has("LiteralPath")
                {
                    // (Folders first, as Get-ChildItem lists them)
                    let mut stages = vec![format!("stat {} 2> /dev/null", self.path_word(&pattern, true)), "sort --by is_dir -r".to_string()];
                    for (key, test) in [("Directory", "$it.is_dir"), ("File", "!$it.is_dir")] {
                        if b.has(key) {
                            match b.get(key).cloned() {
                                Some(value) => {
                                    let on = self.expr(&value).wrapped();
                                    stages.push(format!("where {{ !(bool {on}) || {test} }}"));
                                }
                                None => stages.push(format!("where {{ {test} }}")),
                            }
                        }
                    }
                    for (key, keep) in [("Filter", true), ("Include", true), ("Exclude", false)] {
                        if let Some(patterns) = b.get(key).cloned() {
                            let list = match &patterns {
                                Expr::Array(items) => items.clone(),
                                other => vec![other.clone()],
                            };
                            let tests: Vec<String> = list.iter().map(|p| format!("($it.name | like {})", self.text_word(p))).collect();
                            let test = tests.join(" || ");
                            stages.push(if keep { format!("where {{ {test} }}") } else { format!("where {{ !({test}) }}") });
                        }
                    }
                    if b.has("Name") {
                        stages.push("get name".into());
                    }
                    stages.last_mut().into_iter().for_each(|last| last.push_str(redirects));
                    return Some(Some(stages));
                }
                let mut text = String::from("ls");
                // (-Attributes Directory, File or Hidden, as their switches; others aren't translated)
                if let Some(attributes) = b.get("Attributes").cloned() {
                    match literal_text(&attributes).map(|a| a.to_lowercase()).as_deref() {
                        Some("directory") => text.push_str(" --dirs"),
                        Some("!directory") => text.push_str(" --files"),
                        Some("hidden") => text.push_str(" --hidden"),
                        _ => self.problem("Get-ChildItem -Attributes other than Directory, !Directory or Hidden"),
                    }
                }
                // (A switch set by a value is the flag set by it)
                let flag = |s: &mut Self, key: &str, long: &str, plain: &str, text: &mut String| {
                    if !b.has(key) {
                        return;
                    }
                    match b.get(key).cloned() {
                        Some(value) => text.push_str(&format!(" --{long}=$(bool {})", s.expr(&value).wrapped())),
                        None => text.push_str(&format!(" {plain}")),
                    }
                };
                flag(self, "Recurse", "recurse", "-R", &mut text);
                if let Some(depth) = b.get("Depth").cloned() {
                    text.push_str(&format!(" --depth {}", self.word(&depth)));
                }
                flag(self, "Directory", "dirs", "--dirs", &mut text);
                flag(self, "File", "files", "--files", &mut text);
                flag(self, "Force", "all", "-a", &mut text);
                if b.has("Hidden") {
                    text.push_str(" --hidden");
                }
                if b.has("Name") {
                    text.push_str(" --name");
                }
                if let Some(filter) = b.get("Filter").cloned() {
                    let filter = self.expr(&filter).wrapped();
                    text.push_str(&format!(" --filter {filter}"));
                }
                if let Some(path) = b.get("Path").cloned() {
                    text.push(' ');
                    text.push_str(&self.path_word(&path, true));
                }
                if let Some(path) = b.get("LiteralPath").cloned() {
                    text.push(' ');
                    text.push_str(&self.path_word(&path, false));
                }
                if let Some(path) = b.rest().first().cloned() {
                    text.push(' ');
                    text.push_str(&self.path_word(&path, true));
                }
                // (-Include and -Exclude: names matching any of the patterns kept, or left out. -Include looks only
                // inside a folder named with a wildcard, or with -Recurse: else it finds nothing, as PowerShell's)
                let mut stages = vec![format!("{text}{}", quiet(&b))];
                let wildcard = [b.get("Path"), b.get("LiteralPath"), b.rest().first()].into_iter().flatten().any(|p| literal_text(p).is_some_and(|t| t.contains(['*', '?'])));
                if b.has("Include") && !b.has("Recurse") && !b.has("Depth") && !wildcard {
                    stages.push("where { 1 == 0 }".into());
                }
                for (key, keep) in [("Include", true), ("Exclude", false)] {
                    if let Some(patterns) = b.get(key).cloned() {
                        let list = match &patterns {
                            Expr::Array(items) => items.clone(),
                            other => vec![other.clone()],
                        };
                        let tests: Vec<String> = list.iter().map(|p| format!("($it.name | like {})", self.text_word(p))).collect();
                        let test = tests.join(" || ");
                        stages.push(if keep { format!("where {{ {test} }}") } else { format!("where {{ !({test}) }}") });
                    }
                }
                stages.last_mut().into_iter().for_each(|last| last.push_str(redirects));
                Some(Some(stages))
            }
            "get-item" | "gi" => {
                let b = self.bind("Get-Item", args, &[p(&["Path"]), p(&["LiteralPath"]), sw(&["Force"])], &["Path"]);
                let path = match (b.get("Path").cloned(), b.get("LiteralPath").cloned()) {
                    (Some(p), _) => format!(" {}", self.path_word(&p, true)),
                    (None, Some(p)) => format!(" {}", self.path_word(&p, false)),
                    _ => String::new(),
                };
                one(format!("stat{path}{}{redirects}", quiet(&b)))
            }
            "remove-item" | "ri" | "rm" | "del" | "erase" | "rd" | "rmdir" => {
                let b = self.bind("Remove-Item", args, &[p(&["Path"]), p(&["LiteralPath", "PSPath"]), sw(&["Recurse", "r"]), sw(&["Force"]), p(&["Include"]), p(&["Exclude"]), p(&["Filter"])], &["Path"]);
                for unsupported in ["Include", "Exclude", "Filter"] {
                    if b.has(unsupported) {
                        self.problem(format!("Remove-Item -{unsupported}"));
                    }
                }
                // (An environment variable, on PowerShell's Env: drive, is removed: it was read as a file's path)
                let named: Vec<Expr> = b.get("Path").into_iter().chain(b.get("LiteralPath")).chain(b.rest()).flat_map(|path| match path {
                    Expr::Array(items) => items.clone(),
                    other => vec![other.clone()],
                }).collect();
                if named.iter().any(|path| env_drive_name(path).is_some()) {
                    let [path] = named.as_slice() else {
                        self.problem("Remove-Item of an environment variable with other paths");
                        return Some(None);
                    };
                    let name = env_drive_name(path).map(|name| self.word(&name)).unwrap_or_default();
                    // (One that isn't there is an error, as Remove-Item says, unless the script asked for quiet)
                    let how = if b.quiet { "--set" } else { "--remove" };
                    return one(format!("env-var {how} {name}{}{redirects}", quiet(&b)));
                }
                let mut text = String::from("rm");
                if b.has("Recurse") {
                    text.push_str(" -r");
                }
                if b.has("Force") {
                    text.push_str(" --hidden");
                }
                if b.quiet {
                    text.push_str(" -f");
                }
                let mut paths = Vec::new();
                if let Some(path) = b.get("Path").cloned() {
                    paths.push(self.path_word(&path, true));
                }
                if let Some(path) = b.get("LiteralPath").cloned() {
                    paths.push(self.path_word(&path, false));
                }
                for value in b.rest().to_vec() {
                    paths.push(self.path_word(&value, true));
                }
                if !paths.is_empty() {
                    text.push(' ');
                    text.push_str(&paths.join(" "));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "copy-item" | "cpi" | "copy" | "cp" | "move-item" | "mi" | "move" | "mv" => {
                let copy = lower.starts_with("c");
                let b = self.bind(
                    if copy { "Copy-Item" } else { "Move-Item" },
                    args,
                    &[p(&["Path"]), p(&["LiteralPath"]), p(&["Destination"]), sw(&["Recurse"]), sw(&["Force"]), sw(&["Container"]), sw(&["PassThru"]), p(&["Filter"]), p(&["Include"]), p(&["Exclude"])],
                    &["Path", "Destination"],
                );
                for unsupported in ["Filter", "Include", "Exclude", "PassThru"] {
                    if b.has(unsupported) {
                        self.problem(format!("{} -{unsupported}", if copy { "Copy-Item" } else { "Move-Item" }));
                    }
                }
                let mut text = String::from(if copy { "cp" } else { "mv" });
                if copy && b.has("Recurse") {
                    text.push_str(" -r");
                }
                // (Move-Item keeps a file already at the destination, failing, unless -Force; Copy-Item replaces it)
                if !copy && !b.has("Force") {
                    text.push_str(" -n");
                }
                let from = match (b.get("Path").cloned(), b.get("LiteralPath").cloned()) {
                    (Some(p), _) => self.path_word(&p, true),
                    (None, Some(p)) => self.path_word(&p, false),
                    _ => String::new(),
                };
                if from.is_empty() {
                    self.problem(format!("{} without a path", if copy { "Copy-Item" } else { "Move-Item" }));
                    return Some(None);
                }
                let to = b.get("Destination").cloned().map(|e| self.text_word(&e)).unwrap_or_else(|| ".".into());
                one(format!("{text} {from} {to}{}{redirects}", quiet(&b)))
            }
            "rename-item" | "ren" | "rni" => {
                let b = self.bind("Rename-Item", args, &[p(&["Path"]), p(&["LiteralPath"]), p(&["NewName"]), sw(&["Force"]), sw(&["PassThru"])], &["Path", "NewName"]);
                let path = b.get("Path").or_else(|| b.get("LiteralPath")).cloned().map(|e| self.word(&e)).unwrap_or_default();
                let name = b.get("NewName").cloned().map(|e| self.text_word(&e)).unwrap_or_default();
                // (Rename-Item keeps an item already named so, failing, even with -Force)
                one(format!("mv -n {path} (join-path (dirname {path}) {name}){}{redirects}", quiet(&b)))
            }
            "new-item" | "ni" | "mkdir" | "md" => {
                let b = self.bind("New-Item", args, &[p(&["Path"]), p(&["Name"]), p(&["ItemType", "Type"]), p(&["Value", "Target"]), sw(&["Force"])], &["Path"]);
                let kind = if lower == "mkdir" || lower == "md" {
                    Some("directory".to_string())
                } else {
                    b.get("ItemType").map(|t| literal_text(t).map(|t| t.to_lowercase()).unwrap_or_default())
                };
                let mut path = b.get("Path").cloned().map(|e| self.text_word(&e)).unwrap_or_else(|| ".".into());
                if let Some(name) = b.get("Name").cloned() {
                    path = format!("(join-path {path} {})", self.text_word(&name));
                }
                let text = match kind.as_deref() {
                    // (New-Item gives the item it made, and with -Force makes the folders above it)
                    Some("directory") => format!("mkdir --passthru{} {path}", if b.has("Force") || lower == "mkdir" || lower == "md" { " -p" } else { "" }),
                    Some("file") | None => {
                        let parents = if b.has("Force") { " -p" } else { "" };
                        match b.get("Value").cloned() {
                            Some(value) => format!("save -n{parents} {path} {}; stat {path}", self.text_word(&value)),
                            None => format!("touch --passthru{parents} {path}"),
                        }
                    }
                    Some(link @ ("symboliclink" | "hardlink")) => {
                        let Some(target) = b.get("Value").cloned() else {
                            self.problem("New-Item -ItemType SymbolicLink without -Target");
                            return Some(None);
                        };
                        let hard = if link == "hardlink" { " --hard" } else { "" };
                        let force = if b.has("Force") { " -f" } else { "" };
                        format!("link{hard}{force} {} {path}", self.word(&target))
                    }
                    Some(other) => {
                        self.problem(format!("New-Item -ItemType {other}"));
                        return Some(None);
                    }
                };
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "where-object" | "where" | "?" => match self.where_object(args) {
                Some(text) => one(format!("{text}{redirects}")),
                None => Some(None),
            },
            "foreach-object" | "foreach" | "%" => {
                let b = self.bind(
                    "ForEach-Object",
                    args,
                    &[p(&["Process"]), p(&["MemberName"]), p(&["Begin"]), p(&["End"]), p(&["ThrottleLimit"]), p(&["Parallel"]), p(&["ArgumentList"]), p(&["RemainingScripts"]), sw(&["AsJob"])],
                    &["Process"],
                );
                // (-Parallel's blocks run one after another here, $using: being the script's own variables)
                let mut phases = String::new();
                for (flag, key) in [("--begin", "Begin"), ("--end", "End")] {
                    if let Some(Expr::ScriptBlock(block)) = b.get(key).cloned() {
                        let body = self.it_block(&block);
                        phases.push_str(&format!(" {flag} {body}"));
                    }
                }
                // (ForEach-Object { begin } { process } { end }: three blocks in order)
                let blocks: Vec<Block> = b.rest().iter().filter_map(|e| if let Expr::ScriptBlock(bl) = e { Some(bl.clone()) } else { None }).collect();
                let process = b.get("Process").or_else(|| b.get("Parallel")).or_else(|| b.get("MemberName")).cloned();
                if let (Some(Expr::ScriptBlock(first)), [process_block, rest @ ..]) = (&process, blocks.as_slice()) {
                    let begin = self.it_block(first);
                    let body = self.it_block(process_block);
                    let end = match rest.first() {
                        Some(e) => format!(" --end {}", self.it_block(e)),
                        None => String::new(),
                    };
                    return one(format!("each --begin {begin}{end} {body}{redirects}"));
                }
                match process {
                    Some(Expr::ScriptBlock(block)) => {
                        let body = self.it_block(&block);
                        one(format!("each{phases} {body}{redirects}"))
                    }
                    Some(other) => match literal_text(&other) {
                        Some(member) => one(format!("get {}{redirects}", field_word(&member))),
                        None => {
                            self.problem("ForEach-Object with something other than a block or a property's name");
                            Some(None)
                        }
                    },
                    None => {
                        self.problem("ForEach-Object without a block");
                        Some(None)
                    }
                }
            }
            "select-object" | "select" => {
                let b = self.bind(
                    "Select-Object",
                    args,
                    &[p(&["Property"]), p(&["ExpandProperty"]), p(&["First"]), p(&["Last"]), p(&["Skip"]), p(&["SkipLast"]), sw(&["Unique"]), p(&["Index"]), p(&["ExcludeProperty"])],
                    &["Property"],
                );
                let mut stages = Vec::new();
                if let Some(index) = b.get("Index").cloned() {
                    stages.push(format!("pick --index {}", self.word(&index)));
                }
                if let Some(property) = b.get("Property").cloned() {
                    let exclude = b.get("ExcludeProperty").cloned().map(|e| format!(" --exclude {}", self.word(&e))).unwrap_or_default();
                    // (A single name is that field kept; with -ExpandProperty too, the field's own value is wanted)
                    stages.push(format!("pick{exclude} {}", self.word(&property)));
                } else if let Some(exclude) = b.get("ExcludeProperty").cloned() {
                    stages.push(format!("pick --exclude {} \"*\"", self.word(&exclude)));
                }
                if let Some(n) = b.get("Skip").cloned() {
                    stages.push(format!("skip {}", self.word(&n)));
                }
                // (All but the last n: Task Proxy's list of Pester's tests takes each test's blocks so)
                if let Some(n) = b.get("SkipLast").cloned() {
                    stages.extend(["reverse".to_string(), format!("skip {}", self.word(&n)), "reverse".to_string()]);
                }
                if let Some(n) = b.get("First").cloned() {
                    stages.push(format!("first {}", self.word(&n)));
                }
                if let Some(n) = b.get("Last").cloned() {
                    stages.push(format!("last {}", self.word(&n)));
                }
                if let Some(field) = b.get("ExpandProperty").cloned() {
                    let field = literal_text(&field).map(|f| field_word(&f)).unwrap_or_else(|| self.word(&field));
                    stages.push(format!("get {field}"));
                }
                if b.has("Unique") {
                    stages.push("unique".into());
                }
                // (Select-Object alone passes its input on without its nulls, 2026-12-10: `$x | Select-Object` with $x
                // null gave one null)
                if stages.is_empty() && !self.first_stage {
                    stages.push("where { null != $it }".into());
                }
                stages.last_mut().into_iter().for_each(|last| last.push_str(redirects));
                Some(Some(stages))
            }
            "sort-object" | "sort" => {
                let b = self.bind("Sort-Object", args, &[p(&["Property"]), sw(&["Descending"]), sw(&["Unique"]), sw(&["CaseSensitive"]), p(&["Top"]), p(&["Bottom"]), p(&["Culture"]), sw(&["Stable"])], &["Property"]);
                let mut text = String::from("sort");
                if let Some(by) = b.get("Property").cloned() {
                    match literal_text(&by) {
                        Some(field) => text.push_str(&format!(" --by {}", field_word(&field))),
                        None => {
                            let was = std::mem::replace(&mut self.it, true);
                            let by = self.word(&by);
                            self.it = was;
                            text.push_str(&format!(" --by {by}"));
                        }
                    }
                }
                // (Sorting by culture is how a translated script's sort orders text: the invariant culture's order)
                let _ = b.get("Culture");
                if b.has("CaseSensitive") {
                    text.push_str(" --case-sensitive");
                }
                if b.has("Descending") {
                    text.push_str(" -r");
                }
                if b.has("Unique") {
                    // (Text differing only in case is the same, unless -CaseSensitive)
                    text.push_str(if b.has("CaseSensitive") { " -u" } else { " -u -i" });
                }
                let mut stages = vec![text];
                if let Some(n) = b.get("Top").cloned() {
                    stages.push(format!("first {}", self.word(&n)));
                }
                if let Some(n) = b.get("Bottom").cloned() {
                    stages.push(format!("last {}", self.word(&n)));
                }
                stages.last_mut().into_iter().for_each(|last| last.push_str(redirects));
                Some(Some(stages))
            }
            "join-string" => {
                let b = self.bind(
                    "Join-String",
                    args,
                    &[p(&["Property"]), p(&["Separator"]), p(&["OutputPrefix", "op"]), p(&["OutputSuffix"]), sw(&["SingleQuote"]), sw(&["DoubleQuote"]), p(&["FormatString"]), sw(&["UseCulture"]), p(&["InputObject"])],
                    &["Property", "Separator"],
                );
                if b.get("InputObject").is_some() {
                    self.problem("Join-String -InputObject");
                    return Some(None);
                }
                // (Each item as its text: a property's or a block's value, formatted or quoted, then joined)
                let mut stages = Vec::new();
                match b.get("Property").cloned() {
                    Some(Expr::ScriptBlock(block)) => stages.push(format!("each {}", self.it_block(&block))),
                    Some(property) => match literal_text(&property) {
                        Some(name) if is_word(&name) => stages.push(format!("each {{ $it.{} }}", member_name(&name))),
                        Some(name) => stages.push(format!("each {{ $it[{}] }}", quote(&name))),
                        None => {
                            self.problem("Join-String -Property given as a variable");
                            return Some(None);
                        }
                    },
                    None => {}
                }
                if let Some(format) = b.get("FormatString").cloned() {
                    let format = self.expr(&format).wrapped();
                    stages.push(format!("each {{ format {format} $it }}"));
                }
                if b.has("SingleQuote") {
                    stages.push(String::from("each { \"'\" + (str $it) + \"'\" }"));
                } else if b.has("DoubleQuote") {
                    stages.push(String::from("each { '\"' + (str $it) + '\"' }"));
                }
                // (No separator joins with nothing, -UseCulture too: pwsh's culture on Linux has no list separator)
                let separator = match b.get("Separator").cloned() {
                    Some(sep) => self.expr(&sep).wrapped(),
                    None => String::from("\"\""),
                };
                stages.push(format!("join {separator}"));
                let prefix = b.get("OutputPrefix").cloned().map(|e| self.expr(&e).wrapped());
                let suffix = b.get("OutputSuffix").cloned().map(|e| self.expr(&e).wrapped());
                if prefix.is_some() || suffix.is_some() {
                    let parts: Vec<String> = [prefix, Some(String::from("$it")), suffix].into_iter().flatten().collect();
                    stages.push(format!("each {{ {} }}", parts.join(" + ")));
                }
                one(format!("{}{redirects}", stages.join(" | ")))
            }
            "measure-object" | "measure" => {
                let b = self.bind(
                    "Measure-Object",
                    args,
                    &[p(&["Property"]), sw(&["Sum"]), sw(&["Average"]), sw(&["Maximum"]), sw(&["Minimum"]), sw(&["Line"]), sw(&["Word"]), sw(&["Character"]), sw(&["AllStats"])],
                    &["Property"],
                );
                if b.has("Line") || b.has("Word") || b.has("Character") {
                    self.problem("Measure-Object -Line, -Word or -Character");
                }
                let by = b.get("Property").and_then(literal_text).map(|f| format!(" --by {}", field_word(&f))).unwrap_or_default();
                let all = b.has("AllStats");
                let stats: String = ["Sum", "Average", "Maximum", "Minimum"].iter().filter(|s| all || b.has(s)).map(|s| format!(" --{}", s.to_lowercase())).collect();
                one(format!("measure{by}{stats}{redirects}"))
            }
            "get-command" | "gcm" => {
                let b = self.bind("Get-Command", args, &[p(&["Name"]), p(&["CommandType", "Type"]), sw(&["All"]), p(&["Module"])], &["Name"]);
                // (A cmdlet the translation has is there, as PowerShell has it, though no program has its name)
                if let Some(name) = b.get("Name").and_then(literal_text)
                    && is_cmdlet_name(&name)
                    && Emitter::new().cmdlet(&name.to_lowercase(), &[], "").is_some()
                {
                    return one(format!("echo (object {{Name: {}, CommandType: \"Cmdlet\"}}){redirects}", quote(&name)));
                }
                let Some(name) = b.get("Name").cloned() else {
                    self.problem("Get-Command without a name");
                    return Some(None);
                };
                let name = self.word(&name);
                // (An object, as PowerShell's: scripts read its Source; -CommandType Application looks only for programs)
                let program = b.get("CommandType").and_then(literal_text).is_some_and(|t| t.eq_ignore_ascii_case("Application"));
                one(format!("which --info{} {name}{}{redirects}", if program { " --program" } else { "" }, quiet(&b)))
            }
            "start-sleep" | "sleep" => {
                let b = self.bind("Start-Sleep", args, &[p(&["Seconds", "s"]), p(&["Milliseconds", "m", "ms"]), p(&["Duration"])], &["Seconds"]);
                let text = match (b.get("Seconds").cloned(), b.get("Milliseconds").cloned()) {
                    (Some(s), _) => format!("sleep {}", self.word(&s)),
                    (None, Some(ms)) => match &ms {
                        Expr::Int(n) => format!("sleep {}", number_text(*n as f64 / 1000.0)),
                        other => format!("sleep ({} / 1000)", self.expr(other).wrapped()),
                    },
                    _ => {
                        self.problem("Start-Sleep -Duration");
                        return Some(None);
                    }
                };
                one(format!("{text}{redirects}"))
            }
            "get-date" => {
                let b = self.bind(
                    "Get-Date",
                    args,
                    &[p(&["Date"]), p(&["Format"]), p(&["UFormat"]), sw(&["AsUTC"]), p(&["Year"]), p(&["Month"]), p(&["Day"]), p(&["Hour"]), p(&["Minute"]), p(&["Second"]), p(&["Millisecond"]), p(&["UnixTimeSeconds"])],
                    &["Date"],
                );
                // (-Format is .NET's, which date takes as it is; -UFormat strftime's, as date takes with %)
                let mut text = String::from("date");
                if b.has("AsUTC") {
                    text.push_str(" -u");
                }
                if let Some(date) = b.get("Date").cloned() {
                    text.push_str(&format!(" --parse {}", self.word(&date)));
                }
                if let Some(seconds) = b.get("UnixTimeSeconds").cloned() {
                    text.push_str(&format!(" --unix {}", self.value_word(&seconds)));
                }
                let parts: Vec<(&str, &str)> = [("Year", "year"), ("Month", "month"), ("Day", "day"), ("Hour", "hour"), ("Minute", "minute"), ("Second", "second"), ("Millisecond", "ms")]
                    .into_iter()
                    .filter(|(k, _)| b.has(k))
                    .collect();
                let mut stages = vec![text];
                if !parts.is_empty() {
                    let sets: Vec<String> = parts.iter().map(|(k, flag)| format!("--{flag} {}", b.get(k).cloned().map(|e| self.word(&e)).unwrap_or_default())).collect();
                    stages.push(format!("date-set {}", sets.join(" ")));
                }
                if let Some(f) = b.get("Format").cloned().or_else(|| b.get("UFormat").cloned()) {
                    stages.push(format!("date --format {}", self.word(&f)));
                }
                stages.last_mut().into_iter().for_each(|last| last.push_str(redirects));
                Some(Some(stages))
            }
            "convertfrom-json" => {
                let b = self.bind("ConvertFrom-Json", args, &[p(&["InputObject"]), sw(&["AsHashtable"]), p(&["Depth"]), sw(&["NoEnumerate"])], &["InputObject"]);
                self.enumerate = !b.has("NoEnumerate");
                let value = b.get("InputObject").cloned().map(|e| format!(" {}", self.word(&e))).unwrap_or_default();
                one(format!("from-json{value}{redirects}"))
            }
            "convertto-json" => {
                let b = self.bind("ConvertTo-Json", args, &[p(&["InputObject"]), p(&["Depth"]), sw(&["Compress"]), sw(&["AsArray"]), p(&["EscapeHandling"]), sw(&["EnumsAsStrings"])], &["InputObject"]);
                let compress = if b.has("Compress") { " --compress" } else { "" };
                let depth = b.get("Depth").cloned().map(|e| format!(" --depth {}", self.word(&e))).unwrap_or_default();
                let value = b.get("InputObject").cloned().map(|e| format!(" {}", self.word(&e))).unwrap_or_default();
                one(format!("to-json{compress}{depth}{value}{redirects}"))
            }
            "clear-host" | "cls" | "clear" => one("clear".into()),
            "out-null" => one("ignore".into()),
            "out-string" | "oss" => {
                let b = self.bind("Out-String", args, &[sw(&["Stream"]), p(&["Width"]), p(&["InputObject"]), sw(&["NoNewline"])], &[]);
                let stream = if b.has("Stream") { " --stream" } else { "" };
                let value = b.get("InputObject").cloned().map(|e| format!(" {}", self.word(&e))).unwrap_or_default();
                let no_newline = if b.has("NoNewline") { " --no-newline" } else { "" };
                let width = b.get("Width").cloned().map(|w| format!(" --width {}", self.word(&w))).unwrap_or_default();
                one(format!("out-string{stream}{no_newline}{width}{value}"))
            }
            "out-host" | "oh" => one("each { print $it }".into()),
            _ => self.more_cmdlet(lower, args, redirects),
        }
    }

    /// Where-Object with a block, or `Where-Object Name -eq value`.
    fn where_object(&mut self, args: &[Arg]) -> Option<String> {
        if let [Arg::Value(Expr::ScriptBlock(block))] | [Arg::Param(_, None), Arg::Value(Expr::ScriptBlock(block))] = args {
            let body = self.it_block(block);
            return Some(format!("where {body}"));
        }
        let mut property = None;
        let mut op = None;
        let mut value = None;
        let mut i = 0;
        while i < args.len() {
            match &args[i] {
                Arg::Param(name, attached) => {
                    let lower = name.to_lowercase();
                    match lower.as_str() {
                        "property" => {
                            i += 1;
                            if let Some(Arg::Value(v)) = args.get(i) {
                                property = literal_text(v);
                            }
                        }
                        "value" => {
                            i += 1;
                            if let Some(Arg::Value(v)) = args.get(i) {
                                value = Some(v.clone());
                            }
                        }
                        "filterscript" => {}
                        other => {
                            op = Some(other.to_string());
                            if let Some(v) = attached {
                                value = Some(v.clone());
                            }
                        }
                    }
                }
                Arg::Value(v) if property.is_none() => property = literal_text(v),
                Arg::Value(v) => value = Some(v.clone()),
            }
            i += 1;
        }
        let Some(property) = property else {
            self.problem("Where-Object without a block or a property");
            return None;
        };
        let field = if is_word(&property) { format!("$it.{}", member_name(&property)) } else { format!("$it[{}]", quote(&property)) };
        let text = match (op, value) {
            (Some(op), Some(value)) => {
                let field_expr = Expr::Member(Box::new(Expr::Var(Var { name: "_".into(), scope: None })), property.clone());
                let was = std::mem::replace(&mut self.it, true);
                let text = self.binary(&field_expr, &op, &value).text;
                self.it = was;
                text
            }
            (None, None) => field,
            _ => {
                self.problem("Where-Object with an operator but no value");
                return None;
            }
        };
        Some(format!("where {{ {text} }}"))
    }

    /// A script block kept as a value (given to a function, or in a variable): a block, `$_` in it as `$it`. One
    /// with a param block is a function, so `&` and .Invoke() bind its arguments to its parameters.
    fn block_value(&mut self, block: &Block) -> String {
        let (params, body) = block_params(block);
        if !params.is_empty() || params.advanced || reads_args(&body) {
            return self.block_function(&params, &body);
        }
        let was = std::mem::replace(&mut self.it, true);
        let catch = std::mem::replace(&mut self.catch, false);
        let in_process = std::mem::replace(&mut self.in_process, false);
        let text = self.braces(block);
        self.it = was;
        self.catch = catch;
        self.in_process = in_process;
        text
    }

    /// A script block as a function of its own, made where it's written, its value the function's name: run by
    /// name, its arguments are bound to its parameters and its variables are its own, as PowerShell runs a block.
    fn block_function(&mut self, params: &Params, body: &Block) -> String {
        let name = self.made_name("block");
        let param_text = self.params(params);
        let in_process = std::mem::replace(&mut self.in_process, false);
        let body = self.function_body(params, body);
        self.in_process = in_process;
        format!("(fn {name}({param_text}) {body}; \"{name}\")")
    }

    /// A Where-Object or ForEach-Object block, with `$_` as `$it`.
    fn it_block(&mut self, block: &Block) -> String {
        let was = std::mem::replace(&mut self.it, true);
        let catch = std::mem::replace(&mut self.catch, false);
        let text = if block.stmts.len() == 1 {
            let inner = self.inline(block);
            format!("{{ {inner} }}")
        } else {
            self.braces(block)
        };
        self.it = was;
        self.catch = catch;
        text
    }

    /// A path a cmdlet takes: bare (so its `*` matches files) when `wildcards`, else quoted.
    fn path_word(&mut self, expr: &Expr, wildcards: bool) -> String {
        if wildcards
            && let Expr::Str { parts, .. } = expr
            && let Some(bare) = self.bare_parts(parts)
        {
            return bare;
        }
        self.word(expr)
    }

    /// A word from text parts with no character Proxy Terminal would read otherwise, or none.
    fn bare_parts(&mut self, parts: &[StrPart]) -> Option<String> {
        let mut text = String::new();
        for (i, part) in parts.iter().enumerate() {
            match part {
                StrPart::Text(t) => {
                    if !t.chars().all(|c| !c.is_whitespace() && c != MARK && !";|&<>(){}'\"$`\\#".contains(c)) || t.is_empty() {
                        return None;
                    }
                    text.push_str(t);
                }
                StrPart::Var(v) => {
                    let next_ident = matches!(parts.get(i + 1), Some(StrPart::Text(t)) if t.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.' || c == '['));
                    match self.var_ref(v) {
                        VarRef::Name(name) if next_ident || name.contains('.') => text.push_str(&format!("${{{name}}}")),
                        VarRef::Name(name) => text.push_str(&format!("${name}")),
                        // (In a word, as in text, $true is True and $null nothing)
                        VarRef::Expr(e) if e == "true" => text.push_str("True"),
                        VarRef::Expr(e) if e == "false" => text.push_str("False"),
                        VarRef::Expr(e) if e == "null" => {}
                        VarRef::Expr(_) => return None,
                    }
                }
                StrPart::Sub(_) => return None,
            }
        }
        if text.is_empty() || matches!(text.as_str(), "true" | "false" | "null") { None } else { Some(text) }
    }

    /// A value as one word of a command.
    fn word(&mut self, expr: &Expr) -> String {
        match expr {
            Expr::Int(n) => n.to_string(),
            Expr::Float(f) => number_text(*f),
            Expr::Str { parts, expandable: false } => quote(&parts_text(parts)),
            Expr::Str { parts, .. } => self.string(parts),
            Expr::Bare(parts) => match literal_text(expr) {
                Some(text) if bare_safe(&text) || (text.starts_with('-') && bare_safe(&text)) => text,
                Some(text) => quote(&text),
                None => self.bare_parts(parts).unwrap_or_else(|| self.string(parts)),
            },
            Expr::Var(var) => match self.var_ref(var) {
                VarRef::Name(name) => format!("${name}"),
                VarRef::Expr(e) if matches!(e.as_str(), "true" | "false" | "null") => Ex::atom(e).wrapped(),
                VarRef::Expr(e) => format!("({e})"),
            },
            Expr::ScriptBlock(block) => self.block_value(block),
            Expr::Splat(name) => format!("(splat ${})", self.var_name(name)),
            other => {
                let ex = self.expr(other);
                // (A list or map as a word is in parentheses, where Proxy Terminal reads it as a value)
                if ex.text.starts_with(['[', '{']) {
                    return format!("({})", ex.text);
                }
                if ex.text.starts_with('$') && ex.prec >= 2 && !ex.text.contains(' ') { ex.text } else { ex.wrapped() }
            }
        }
    }

    /// A value as one word of a command that takes values as PowerShell's functions do: a number stays a number
    /// (a bare `4` would be text, and `4 * 2` then `44`).
    fn value_word(&mut self, expr: &Expr) -> String {
        let word = self.word(expr);
        if number_like(&word) { format!("({word})") } else { word }
    }

    /// Double-quoted text in Proxy Terminal.
    fn string(&mut self, parts: &[StrPart]) -> String {
        let mut text = String::from("\"");
        for (i, part) in parts.iter().enumerate() {
            match part {
                StrPart::Text(t) => text.push_str(&escape_text(t)),
                StrPart::Var(v) => {
                    let next_ident = matches!(parts.get(i + 1), Some(StrPart::Text(t)) if t.starts_with(|c: char| c.is_alphanumeric() || c == '_'));
                    match (v.name.to_lowercase().as_str(), &v.scope) {
                        ("true", None) => text.push_str("True"),
                        ("false", None) => text.push_str("False"),
                        ("null", None) => {}
                        _ => match self.var_ref(v) {
                            VarRef::Name(name) if next_ident || name.contains('.') => text.push_str(&format!("${{{name}}}")),
                            VarRef::Name(name) => text.push_str(&format!("${name}")),
                            VarRef::Expr(e) => text.push_str(&format!("$({e})")),
                        },
                    }
                }
                StrPart::Sub(block) => {
                    let inner = self.inline(block);
                    text.push_str(&format!("$({inner})"));
                }
            }
        }
        text.push('"');
        text
    }

    /// A variable's name in Proxy Terminal: in small letters (PowerShell's are any case), away from its own.
    fn var_name(&self, name: &str) -> String {
        own_variable(name)
    }

    fn var_ref(&mut self, var: &Var) -> VarRef {
        let lower = var.name.to_lowercase();
        match var.scope.as_deref() {
            // (A name that isn't a word, as ${env:ProgramFiles(x86)}, by its name as text)
            Some("env") if !var.name.chars().all(|c| c.is_alphanumeric() || c == '_') => return VarRef::Expr(format!("$env[{}]", quote(&var.name))),
            Some("env") => return VarRef::Name(format!("env.{}", var.name)),
            Some("using") => {
                if let Some(usings) = self.usings.as_mut()
                    && !usings.iter().any(|u| u.name.eq_ignore_ascii_case(&var.name))
                {
                    usings.push(var.clone());
                }
                return VarRef::Name(self.var_name(&var.name));
            }
            Some("global" | "script" | "local" | "private") | None => {}
            Some(other) => {
                self.problem(format!("the ${other}: drive"));
                return VarRef::Name(lower);
            }
        }
        match lower.as_str() {
            "_" | "psitem" if !self.it && self.switch_var.is_some() => VarRef::Name(self.switch_var.clone().unwrap_or_default()),
            "_" | "psitem" if self.catch && self.trapping && !self.it => VarRef::Name("trap_error".into()),
            "_" | "psitem" if self.catch && !self.it => VarRef::Name("error".into()),
            "_" | "psitem" => {
                if !self.it {
                    self.problem("$_ outside Where-Object, ForEach-Object or catch");
                }
                VarRef::Name("it".into())
            }
            "true" => VarRef::Expr("true".into()),
            "false" => VarRef::Expr("false".into()),
            "null" => VarRef::Expr("null".into()),
            "lastexitcode" => VarRef::Name("exitcode".into()),
            "?" => VarRef::Expr("$? == 0".into()),
            "psscriptroot" => VarRef::Name("scriptdir".into()),
            "pscommandpath" => VarRef::Name("scriptpath".into()),
            "home" => VarRef::Name("HOME".into()),
            "pwd" => VarRef::Expr("(pwd --ps)".into()),
            "iswindows" => VarRef::Expr("$os == \"windows\"".into()),
            "islinux" => VarRef::Expr("$os == \"linux\"".into()),
            "ismacos" => VarRef::Expr("$os == \"macos\"".into()),
            "matches" => VarRef::Name("matches".into()),
            "args" => VarRef::Name("args".into()),
            "input" => VarRef::Name("input".into()),
"pid" => VarRef::Name("pid".into()),
            "psboundparameters" => VarRef::Name("psbound".into()),
            "psversiontable" => VarRef::Expr("{PSVersion: (version \"7.5.0\"), PSEdition: \"Core\", Platform: (if $os == \"windows\" { \"Win32NT\" } else { \"Unix\" }), OS: $os}".into()),
            "psstyle" => VarRef::Expr("{}".into()),
            // ($switch is the switch's enumerator only in a switch: elsewhere a variable like any, as a Pester test's
            // -ForEach item's Switch key makes it, 2026-12-10)
            "switch" if self.switch_var.is_none() => VarRef::Name(self.var_name(&var.name)),
            "host" => VarRef::Expr("(ps-host)".into()),
            "erroractionpreference" | "executioncontext" | "error" | "$" | "^" | "pshome" | "profile" | "shellid" | "stacktrace" | "myinvocation" | "this" | "sender" | "event" | "foreach" | "switch" | "nestedpromptlevel" | "pscmdlet" => {
                self.problem(format!("${}", var.name));
                VarRef::Name(lower)
            }
            _ => VarRef::Name(self.var_name(&var.name)),
        }
    }

    // Expressions

    fn expr(&mut self, expr: &Expr) -> Ex {
        // (A value's statements, `$( )` and blocks, put out what they put out, in a class's method too)
        let in_method = std::mem::replace(&mut self.in_method, false);
        let ex = self.expr_of(expr);
        self.in_method = in_method;
        ex
    }

    fn expr_of(&mut self, expr: &Expr) -> Ex {
        match expr {
            Expr::Int(n) => Ex::atom(n.to_string()),
            Expr::Float(f) => Ex::atom(number_text(*f)),
            Expr::Str { parts, expandable } => {
                if !expandable || parts.iter().all(|p| matches!(p, StrPart::Text(_))) {
                    Ex::atom(quote(&parts_text(parts)))
                } else {
                    Ex::atom(self.string(parts))
                }
            }
            Expr::Bare(parts) => match literal_text(expr) {
                Some(text) => Ex::atom(quote(&text)),
                None => Ex::atom(self.string(parts)),
            },
            Expr::Var(var) => match self.var_ref(var) {
                VarRef::Name(name) => Ex::atom(format!("${name}")),
                VarRef::Expr(e) if e.contains(' ') => Ex::op(e),
                VarRef::Expr(e) => Ex::atom(if e == "pwd" { "(pwd)".into() } else { e }),
            },
            Expr::Splat(name) => {
                self.problem(format!("splatting (@{name})"));
                Ex::atom("null")
            }
            Expr::Array(items) => {
                let items: Vec<String> = items.iter().map(|i| self.expr(i).text).collect();
                Ex::atom(format!("[{}]", items.join(", ")))
            }
            Expr::SubArray(block) => {
                if block.stmts.is_empty() {
                    return Ex::atom("[]");
                }
                if let [S { kind: K::Chain(chain), .. }] = block.stmts.as_slice()
                    && let Some(Expr::Array(items)) = single_expr(chain)
                {
                    let items: Vec<String> = items.iter().map(|i| self.expr(i).text).collect();
                    return Ex::atom(format!("[{}]", items.join(", ")));
                }
                // (A variable's value: null is a list of one null, as @($null) is)
                if let [S { kind: K::Chain(chain), .. }] = block.stmts.as_slice()
                    && let Some(expr @ (Expr::Var(_) | Expr::Member(..) | Expr::Index(..))) = single_expr(chain)
                    && pure(expr)
                {
                    let value = self.expr(expr).wrapped();
                    return Ex::atom(format!("(if null == {value} {{ [null] }} else {{ {value} | list }})"));
                }
                let inner = self.inline(block);
                // (Statements, or more than one, are run as one value first, then made a list)
                if matches!(block.stmts.as_slice(), [S { kind: K::Chain(_), .. }]) {
                    Ex::atom(format!("({inner} | list)"))
                } else {
                    Ex::atom(format!("(({inner}) | list)"))
                }
            }
            Expr::Sub(block) => {
                let inner = self.inline(block);
                Ex::atom(format!("({inner})"))
            }
            Expr::Paren(value) => match value.as_ref() {
                Value::Chain(chain) if chain.rest.is_empty() && single_expr(chain).is_some() => {
                    let inner = self.expr(single_expr(chain).expect("one"));
                    Ex::atom(inner.wrapped())
                }
                Value::Chain(chain) => {
                    let text = self.chain(chain);
                    Ex::atom(format!("({text})"))
                }
                Value::Stmt(stmt) => {
                    let text = self.stmt(stmt);
                    Ex::atom(format!("({text})"))
                }
            },
            // ([ordered]@{}: a map of its own kind, which PowerShell names OrderedDictionary)
            Expr::Hash { entries, ordered: true } => {
                let map = self.expr(&Expr::Hash { entries: entries.clone(), ordered: false });
                Ex::atom(format!("(ordered {})", map.text))
            }
            Expr::Hash { entries, .. } => {
                let mut items = Vec::new();
                for (key, value) in entries {
                    let key = match literal_text(key) {
                        Some(k) if k.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') && k.starts_with(|c: char| c.is_alphabetic() || c == '_') => k,
                        Some(k) => format!("\"{}\"", escape_text(&k)),
                        None => {
                            // (A key made as the script runs: the map is made by map-of)
                            return self.computed_map(entries);
                        }
                    };
                    let value = match value {
                        Value::Chain(chain) => match single_expr(chain).filter(|_| chain.rest.is_empty()) {
                            Some(e) => self.expr(e).text,
                            None => format!("({})", self.chain(chain)),
                        },
                        Value::Stmt(stmt) => format!("({})", self.stmt(stmt)),
                    };
                    items.push(format!("{key}: {value}"));
                }
                Ex::atom(format!("{{{}}}", items.join(", ")))
            }
            Expr::ScriptBlock(block) => Ex::atom(self.block_value(block)),
            Expr::Member(target, name) => self.member(target, name),
            Expr::Static(ty, name) if self.class_of(ty).is_some() => Ex::atom(format!("${}", self.class_prop(ty, name))),
            Expr::Static(ty, name) => self.static_member(ty, name),
            Expr::Invoke(target, method, args) => self.method(target, method, args),
            Expr::StaticInvoke(ty, method, args) if self.class_of(ty).is_some() => {
                let words: String = args.iter().map(|a| format!(" {}", self.value_word(a))).collect();
                Ex::atom(format!("({}{words})", self.class_method(ty, method)))
            }
            Expr::StaticInvoke(ty, method, args) => self.static_method(ty, method, args),
            Expr::Index(target, index) => {
                let target = self.expr(target);
                let index = self.expr(index).text;
                Ex::atom(format!("{}[{index}]", accessible(target)))
            }
            Expr::Unary(op, inner) => match op.as_str() {
                "not" => {
                    let inner = self.expr(inner);
                    Ex { text: format!("!{}", inner.wrapped()), prec: 1 }
                }
                // (Taken from 0: a `-` where a command starts would be read as a word)
                "-" => {
                    let inner = self.expr(inner).wrapped();
                    Ex::atom(format!("(0 - {inner})"))
                }
                "split" => {
                    let inner = self.expr(inner).wrapped();
                    Ex::atom(format!("({inner} | split | list)"))
                }
                "join" => {
                    let inner = self.expr(inner).wrapped();
                    Ex::atom(format!("({inner} | join)"))
                }
                "bnot" => {
                    let inner = self.word(inner);
                    Ex::atom(format!("(bits not {inner})"))
                }
                // (`$a[++$i]`: the variable stepped, its value after as the value)
                "++" | "--" => match self.target(inner) {
                    Some(path) => {
                        let value = self.expr(inner).wrapped();
                        Ex::atom(format!("(let {path} {} 1; {value})", if op == "++" { "+=" } else { "-=" }))
                    }
                    None => {
                        self.problem(format!("{op} on something other than a variable"));
                        Ex::atom("null")
                    }
                },
                other => {
                    self.problem(format!("the {other} operator in an expression"));
                    Ex::atom("null")
                }
            },
            // (`$a[$i++]`: the variable stepped, its value before as the value)
            Expr::Postfix(target, op) if op == "++" || op == "--" => match self.target(target) {
                Some(path) => {
                    let was = self.made_name("was");
                    let value = self.expr(target).wrapped();
                    Ex::atom(format!("(let {was} = {value}; let {path} {} 1; ${was})", if op == "++" { "+=" } else { "-=" }))
                }
                None => {
                    self.problem(format!("{op} on something other than a variable"));
                    Ex::atom("null")
                }
            },
            Expr::Postfix(_, op) => {
                self.problem(format!("{op} inside an expression"));
                Ex::atom("null")
            }
            Expr::Binary(left, op, right) => self.binary(left, op, right),
            Expr::Ternary(cond, yes, no) => {
                let cond = self.expr(cond).text;
                let yes = self.expr(yes).text;
                let no = self.expr(no).text;
                Ex::atom(format!("(if {cond} {{ {yes} }} else {{ {no} }})"))
            }
            Expr::Cast(ty, inner) => self.cast(ty, inner),
            Expr::Type(ty) => {
                self.problem(format!("the type [{ty}] as a value"));
                Ex::atom("null")
            }
        }
    }

    /// A map whose keys (some of them) are made as the script runs.
    fn computed_map(&mut self, entries: &[(Expr, Value)]) -> Ex {
        let mut words = Vec::new();
        for (key, value) in entries {
            words.push(self.word(key));
            words.push(match value {
                Value::Chain(chain) => match single_expr(chain).filter(|_| chain.rest.is_empty()) {
                    Some(e) => self.word(e),
                    None => format!("({})", self.chain(chain)),
                },
                Value::Stmt(stmt) => format!("({})", self.stmt(stmt)),
            });
        }
        Ex::atom(format!("(map-of {})", words.join(" ")))
    }

    fn cast(&mut self, ty: &str, inner: &Expr) -> Ex {
        let lower = ty.to_lowercase();
        let lower = lower.trim_start_matches("system.");
        let inner_text = |s: &mut Self| s.expr(inner).wrapped();
        match lower {
            // ([int][char]x: the character's number, which the types holding less than a character's check)
            _ if whole_type(lower).is_some() && matches!(inner, Expr::Cast(t, _) if t.eq_ignore_ascii_case("char")) => {
                let Expr::Cast(_, of) = inner else { unreachable!("matched") };
                let code = match of.as_ref() {
                    Expr::Int(n) => n.to_string(),
                    other => format!("(char --code {})", self.word(other)),
                };
                match whole_type(lower).flatten() {
                    Some(ty @ ("byte" | "sbyte" | "int16")) => Ex::atom(whole_cast(Some(ty), &code)),
                    _ => Ex::atom(code),
                }
            }
            _ if whole_type(lower).is_some() => {
                let text = inner_text(self);
                Ex::atom(whole_cast(whole_type(lower).flatten(), &text))
            }
            "double" | "float" | "single" | "decimal" => Ex::atom(format!("(float {})", inner_text(self))),
            "string" => Ex::atom(format!("(str {})", inner_text(self))),
            "bool" | "boolean" | "switch" => Ex::atom(format!("(bool {})", self.expr(inner).arg())),
            // (A variable or its part holding $null is $null as an array, as PowerShell casts it; one holding an array
            // is that same array, while a .NET collection (not an array to is-type) becomes a new array)
            "array" | "object[]" if matches!(inner, Expr::Var(_) | Expr::Member(..) | Expr::Index(..)) => {
                let text = inner_text(self);
                Ex::atom(format!("(if null == {text} {{ null }} else if (is-type {text} \"array\") {{ {text} }} else {{ {text} | list }})"))
            }
            "string[]" | "collections.arraylist" if matches!(inner, Expr::Var(_) | Expr::Member(..) | Expr::Index(..)) => {
                let text = inner_text(self);
                let of = if lower == "string[]" { "System.String[]".to_string() } else { "System.Collections.ArrayList".to_string() };
                Ex::atom(format!("(if null == {text} {{ null }} else {{ {text} | list --of {} }})", quote(&of)))
            }
            "array" | "object[]" => Ex::atom(format!("({} | list)", inner_text(self))),
            "string[]" => Ex::atom(format!("({} | list --of \"System.String[]\")", inner_text(self))),
            "collections.arraylist" => Ex::atom(format!("({} | list --of \"System.Collections.ArrayList\")", inner_text(self))),
            "ordered" | "hashtable" | "object" => self.expr(inner),
            // (An object, not a hashtable: it shows as a table of its fields)
            "pscustomobject" | "psobject" => Ex::atom(format!("(object {})", self.word(inner))),
            "void" => {
                let text = self.expr(inner).text;
                Ex::atom(format!("({text} | ignore)"))
            }
            _ => match self.more_cast(lower, inner) {
                Some(ex) => ex,
                None => {
                    self.problem(format!("the cast [{ty}]"));
                    Ex::atom("null")
                }
            },
        }
    }

    fn binary(&mut self, left: &Expr, op: &str, right: &Expr) -> Ex {
        // (An operator's c form minds case and its i form ignores it, as the plain one does: -ceq, -ieq, -eq)
        let unprefixed = |prefix: char| {
            op.strip_prefix(prefix).filter(|rest| COMPARISON.contains(rest) && !matches!(op, "in" | "is" | "isnot" | "contains"))
        };
        let (base, case_sensitive) = match (unprefixed('c'), unprefixed('i')) {
            (Some(rest), _) => (rest, true),
            (None, Some(rest)) => (rest, false),
            _ => (op, false),
        };
        match base {
            "and" | "or" => {
                let l = self.logical_side(left);
                let r = self.logical_side(right);
                Ex::op(format!("{l} {} {r}", if base == "and" { "&&" } else { "||" }))
            }
            "xor" => {
                let l = self.expr(left).wrapped();
                let r = self.expr(right).wrapped();
                Ex::op(format!("(bool {l}) != (bool {r})"))
            }
            "eq" | "ne" | "gt" | "ge" | "lt" | "le" => {
                let l = self.expr(left).wrapped();
                let r = self.expr(right).wrapped();
                // (Text compared ignoring case, as PowerShell compares it, unless the c form asked otherwise)
                // (A number on either side compares as numbers, where case can't matter: the plain symbol reads best)
                let numeric = [left, right].iter().any(|e| matches!(e, Expr::Int(_) | Expr::Float(_)));
                // (Text ordered minding case is ordered by the comparison itself: in a translated script `<` and `>` order
                // text as .NET's culture does, a small letter before its capital)
                let symbol = match (base, case_sensitive || numeric) {
                    ("eq", true) => "==",
                    ("ne", true) => "!=",
                    ("gt", true) => ">",
                    ("ge", true) => ">=",
                    ("lt", true) => "<",
                    ("le", true) => "<=",
                    ("eq", false) => "eqi",
                    ("ne", false) => "nei",
                    ("gt", false) => "gti",
                    ("ge", false) => "gei",
                    ("lt", false) => "lti",
                    _ => "lei",
                };
                Ex::op(format!("{l} {symbol} {r}"))
            }
            "match" | "notmatch" => {
                let l = self.expr(left).wrapped();
                let pattern = self.pattern(right, !case_sensitive);
                Ex::op(format!("{l} {} {pattern}", if base == "match" { "=~" } else { "!~" }))
            }
            "like" | "notlike" => {
                let l = self.expr(left).arg();
                let pattern = self.text_word(right);
                let flag = if case_sensitive { " -c" } else { "" };
                // (The left side whole, so a list on it is filtered, as PowerShell's -like filters an array)
                let not = if base == "like" { "" } else { " --not" };
                Ex::atom(format!("(like{flag}{not} --of {l} {pattern})"))
            }
            "replace" => {
                let l = self.expr(left).wrapped();
                let (pattern, with) = match right {
                    Expr::Array(items) if items.len() == 2 => (items[0].clone(), Some(items[1].clone())),
                    Expr::Array(items) if items.len() == 1 => (items[0].clone(), None),
                    other => (other.clone(), None),
                };
                let pattern = self.word(&pattern);
                let with = with.map(|w| self.word(&w)).unwrap_or_else(|| "\"\"".into());
                let flag = if case_sensitive { "" } else { " -i" };
                Ex::atom(format!("({l} | replace -r{flag} {pattern} {with})"))
            }
            "split" => {
                let l = self.expr(left).wrapped();
                // (-split pattern, count: at most that many parts)
                let (pattern, count) = match right {
                    Expr::Array(items) if items.len() == 2 => (items[0].clone(), Some(self.word(&items[1]))),
                    other => (other.clone(), None),
                };
                let pattern = self.pattern(&pattern, !case_sensitive);
                let count = count.map(|c| format!(" --count {c}")).unwrap_or_default();
                Ex::atom(format!("({l} | split -r{count} {pattern} | list)"))
            }
            "join" => {
                let l = self.expr(left).wrapped();
                let separator = self.word(right);
                Ex::atom(format!("({l} | join {separator})"))
            }
            "contains" | "notcontains" => {
                let l = self.expr(left).wrapped();
                let r = self.expr(right).wrapped();
                let word = match (base == "contains", case_sensitive) {
                    (true, true) => "in",
                    (false, true) => "not-in",
                    (true, false) => "ini",
                    (false, false) => "not-ini",
                };
                Ex::op(format!("{r} {word} {l}"))
            }
            "in" | "notin" => {
                let l = self.expr(left).wrapped();
                let r = self.expr(right).wrapped();
                let word = match (base == "in", case_sensitive) {
                    (true, true) => "in",
                    (false, true) => "not-in",
                    (true, false) => "ini",
                    (false, false) => "not-ini",
                };
                Ex::op(format!("{l} {word} {r}"))
            }
            "f" => {
                let template = self.word(left);
                let values: Vec<Expr> = match right {
                    Expr::Array(items) => items.clone(),
                    other => vec![other.clone()],
                };
                // (A number given as one, so a format .NET can't read with it fails as there)
                let words: Vec<String> = values.iter().map(|v| as_arg(&self.word(v))).collect();
                Ex::atom(format!("(format {template} {})", words.join(" ")))
            }
            "+" | "-" | "*" | "/" | "%" => {
                let l = self.expr(left).wrapped();
                let r = self.expr(right).wrapped();
                Ex::op(format!("{l} {op} {r}"))
            }
            "??" => {
                let l = self.expr(left).wrapped();
                let r = self.expr(right).text;
                Ex::atom(format!("(if null != {l} {{ {l} }} else {{ {r} }})"))
            }
            ".." => {
                let l = self.expr(left).wrapped();
                let r = self.expr(right).wrapped();
                Ex::op(format!("{l}..{r}"))
            }
            "is" | "isnot" => {
                let ty = match right {
                    Expr::Type(t) => t.clone(),
                    other => literal_text(other).unwrap_or_default(),
                };
                let test = format!("(is-type {} {})", self.expr(left).arg(), quote(&ty));
                if base == "is" { Ex::atom(test) } else { Ex { text: format!("!{test}"), prec: 1 } }
            }
            "band" | "bor" | "bxor" | "shl" | "shr" => {
                let l = self.word(left);
                let r = self.word(right);
                let op = match base {
                    "band" => "and",
                    "bor" => "or",
                    "bxor" => "xor",
                    other => other,
                };
                Ex::atom(format!("(bits {op} {l} {r})"))
            }
            "as" => {
                let ty = match right {
                    Expr::Type(t) => t.clone(),
                    other => literal_text(other).unwrap_or_default(),
                };
                // (-as gives $null for a value that doesn't convert, where the cast stops the script; only the
                // conversion: a command on the left that fails still stops it, so it's run first)
                if pure(left) {
                    let cast = self.cast(&ty, left).text;
                    return Ex::atom(format!("(try {{ {cast} }} catch {{ null }})"));
                }
                let value = self.expr(left).text;
                let name = self.made_name("as");
                let cast = self.cast(&ty, &Expr::Var(Var { name: name.clone(), scope: None })).text;
                Ex::atom(format!("(let {name} = {value}; try {{ {cast} }} catch {{ null }})"))
            }
            other => {
                self.problem(format!("the -{other} operator"));
                Ex::atom("null")
            }
        }
    }

    /// One side of `-and` or `-or`: in parentheses only when it is itself a chain. A side that isn't true or false
    /// itself is made so, since `-and` and `-or` give True or False, not one of their sides.
    fn logical_side(&mut self, expr: &Expr) -> String {
        if !is_boolean(expr) {
            return format!("(bool {})", self.expr(expr).arg());
        }
        let ex = self.expr(expr);
        if ex.text.contains("&&") || ex.text.contains("||") { format!("({})", ex.text) } else { ex.text }
    }

    /// A regular expression, ignoring case as PowerShell's operators do.
    fn pattern(&mut self, expr: &Expr, ignore_case: bool) -> String {
        match literal_text(expr) {
            // (A pattern starting with a group, `(?:...)`, still ignores case, 2026-12-10: only one starting with its own
            // flags, `(?i)` or `(?-i)`, says for itself)
            Some(text) if ignore_case && text.chars().any(char::is_alphabetic) && !starts_with_flags(&text) => quote(&format!("(?i){text}")),
            Some(text) => quote(&text),
            None if ignore_case => format!("(\"(?i)\" + {})", self.expr(expr).wrapped()),
            None => self.expr(expr).wrapped(),
        }
    }

    fn member(&mut self, target: &Expr, name: &str) -> Ex {
        let lower = name.to_lowercase();
        if let Some(ex) = self.typed_member(target, &lower) {
            return ex;
        }
        // $MyInvocation.MyCommand.Path and its kin
        if let Expr::Member(inner, middle) = target
            && matches!(inner.as_ref(), Expr::Var(v) if v.name.eq_ignore_ascii_case("MyInvocation"))
            && middle.eq_ignore_ascii_case("MyCommand")
        {
            return match lower.as_str() {
                "path" | "definition" | "source" => Ex::atom("$scriptpath"),
                "name" => Ex::atom("(basename $scriptpath)"),
                _ => {
                    self.problem(format!("$MyInvocation.MyCommand.{name}"));
                    Ex::atom("null")
                }
            };
        }
        if let Expr::Var(v) = target
            && v.name.eq_ignore_ascii_case("MyInvocation")
            && lower == "mycommand"
        {
            return Ex::atom("$scriptpath");
        }
        // An object's properties, each with its Name and Value: $x.psobject.Properties
        if lower == "properties"
            && let Expr::Member(inner, middle) = target
            && middle.eq_ignore_ascii_case("psobject")
        {
            let base = self.expr(inner).wrapped();
            return Ex::atom(format!("(entries {base})"));
        }
        // A failed web request's status in catch: $_.Exception.Response.StatusCode (and its .value__)
        let status_of = |e: &Expr| {
            matches!(e, Expr::Member(response, r) if r.eq_ignore_ascii_case("Response")
                && matches!(response.as_ref(), Expr::Member(item, x) if x.eq_ignore_ascii_case("Exception")
                    && matches!(item.as_ref(), Expr::Var(v) if v.name == "_" || v.name.eq_ignore_ascii_case("PSItem"))))
        };
        if self.catch && !self.it {
            if lower == "statuscode" && status_of(target) {
                return Ex::atom("$errorstatus");
            }
            if lower == "value__" && matches!(target, Expr::Member(code, c) if c.eq_ignore_ascii_case("StatusCode") && status_of(code)) {
                return Ex::atom("$errorstatus");
            }
        }
        // An error's message in catch
        if self.catch && !self.it && matches!(target, Expr::Var(v) if v.name == "_" || v.name.eq_ignore_ascii_case("PSItem")) && matches!(lower.as_str(), "exception" | "message" | "errordetails") {
            return Ex::atom(if self.trapping { "$trap_error" } else { "$error" });
        }
        if let Expr::Member(inner, middle) = target
            && self.catch
            && !self.it
            && matches!(inner.as_ref(), Expr::Var(v) if v.name == "_" || v.name.eq_ignore_ascii_case("PSItem"))
            && (middle.eq_ignore_ascii_case("Exception") || middle.eq_ignore_ascii_case("ErrorDetails"))
        {
            return Ex::atom(if self.trapping { "$trap_error" } else { "$error" });
        }
        // Paths given as objects: (Resolve-Path x).Path; the location's, (Get-Location).Path and $PWD.Path, as text
        if matches!(lower.as_str(), "path" | "providerpath") && returns_path(target) {
            return self.expr(target);
        }
        if matches!(lower.as_str(), "path" | "providerpath") && is_location(target) {
            return Ex::atom("(pwd)");
        }
        let base = self.expr(target);
        // (A member whose name isn't a word, as 'test:min' is, read by its name as text)
        if !is_word(name) {
            return Ex::atom(format!("{}[{}]", accessible(base), quote(name)));
        }
        Ex::atom(format!("{}.{}", accessible(base), member_name(name)))
    }

    fn static_member(&mut self, ty: &str, name: &str) -> Ex {
        let ty = type_key(ty);
        let lower = name.to_lowercase();
        match (ty.as_str(), lower.as_str()) {
            ("environment", "newline") => Ex::atom("\"\\n\""),
            ("io.path", "pathseparator") => Ex::atom("(if $os == \"windows\" { \";\" } else { \":\" })"),
            ("io.path", "directoryseparatorchar") => Ex::atom("(if $os == \"windows\" { \"\\\\\" } else { \"/\" })"),
            ("string", "empty") => Ex::atom("\"\""),
            ("int" | "int32", "maxvalue") => Ex::atom("2147483647"),
            ("datetime", "now") => Ex::atom("(date)"),
            ("datetime", "utcnow") => Ex::atom("(date -u)"),
            _ => match self.more_static_member(&ty, &lower, name) {
                Some(ex) => ex,
                None => {
                    self.problem(format!("[{ty}]::{name}"));
                    Ex::atom("null")
                }
            },
        }
    }

    fn static_method(&mut self, ty: &str, method: &str, args: &[Expr]) -> Ex {
        let ty_key = type_key(ty);
        let lower = method.to_lowercase();
        // (A stopwatch: made started, or stopped)
        if dotnet::is_stopwatch(ty) && args.is_empty() && matches!(lower.as_str(), "startnew" | "new") {
            return Ex::atom(if lower == "startnew" { "(stopwatch new --start)" } else { "(stopwatch new)" });
        }
        // (A file's permissions on Linux and macOS, as [System.IO.UnixFileMode]'UserRead, UserExecute' names them,
        // 2026-12-10: the scripts' tests make their stand-in programs runnable so)
        if ty_key == "io.file" && lower == "setunixfilemode" && args.len() == 2 {
            let path = self.word(&args[0]);
            let mode = match &args[1] {
                Expr::Cast(cast, inner) if type_key(cast) == "io.unixfilemode" => self.word(inner),
                other => self.word(other),
            };
            return Ex::atom(format!("(file-mode {path} {mode})"));
        }
        let words: Vec<String> = args.iter().map(|a| if matches!(a, Expr::ScriptBlock(_)) { String::new() } else { self.word(a) }).collect();
        let call = |name: &str| Ex::atom(format!("({name} {})", words.join(" ")));
        match (ty_key.as_str(), lower.as_str(), args.len()) {
            ("io.path", "gettemppath", 0) => Ex::atom("(tempdir)"),
            ("io.path", "join", _) => call("join-path"),
            // (Combine starts again at a part that is a whole path)
            ("io.path", "combine", _) if !words.is_empty() => {
                // (The path so far: a value worked out as the script runs, then parts joined on)
                let joined = |so_far: &Option<String>, parts: &[String]| match (so_far, parts) {
                    (Some(value), []) => value.clone(),
                    (None, [one]) => one.clone(),
                    (Some(value), parts) => format!("(join-path {value} {})", parts.join(" ")),
                    (None, parts) => format!("(join-path {})", parts.join(" ")),
                };
                let mut so_far: Option<String> = None;
                let mut parts = vec![words[0].clone()];
                for (word, arg) in words.iter().zip(args).skip(1) {
                    // (A part starting with / is a whole path everywhere; \ and C: only on Windows, so they're asked of
                    // the computer as the script runs)
                    match literal_text(arg) {
                        Some(t) if t.starts_with('/') => {
                            so_far = None;
                            parts = vec![word.clone()];
                        }
                        Some(t) if !t.starts_with('\\') && t.chars().nth(1) != Some(':') => parts.push(word.clone()),
                        _ => {
                            let path = joined(&so_far, &parts);
                            so_far = Some(format!("(if (full-path --is-rooted {word}) {{ {word} }} else {{ join-path {path} {word} }})"));
                            parts.clear();
                        }
                    }
                }
                let path = joined(&so_far, &parts);
                Ex::atom(if path.starts_with('(') { path } else { format!("(str {path})") })
            }
            ("io.path", "getfilename", 1) => call("basename"),
            ("io.path", "getfilenamewithoutextension", 1) => call("basename --stem"),
            ("io.path", "getextension", 1) => call("basename --ext"),
            ("io.path", "getdirectoryname", 1) => call("dirname"),
            // (A file's methods are checked as .NET checks them, failing as it throws: `dotnet`)
            ("io.file", "readalltext", n @ (1 | 2)) => Ex::atom(format!("(dotnet-call File.ReadAllText {n} cat {})", words[0])),
            ("io.file", "readalllines", n @ (1 | 2)) => Ex::atom(format!("(dotnet-call File.ReadAllLines {n} cat --lines {})", words[0])),
            ("io.file", "writealltext", n @ (2 | 3)) => Ex::atom(format!("(dotnet-call File.WriteAllText {n} save -n {} {})", words[0], words[1])),
            ("io.file", "writealllines", n @ (2 | 3)) => Ex::atom(format!("(dotnet-call File.WriteAllLines {n} save {} {})", words[0], words[1])),
            ("io.file", "appendalltext", n @ (2 | 3)) => Ex::atom(format!("(dotnet-call File.AppendAllText {n} save -a -n {} {})", words[0], words[1])),
            ("io.file", "exists", 1) => call("exists --file"),
            ("io.directory", "exists", 1) => call("exists --dir"),
            ("io.directory", "createdirectory", 1) => call("dotnet-call Directory.CreateDirectory 1 mkdir -p"),
            ("regex" | "text.regularexpressions.regex", "escape", 1) => call("regex-escape"),
            ("regex" | "text.regularexpressions.regex", "ismatch", 2) => {
                let text = self.expr(&args[0]).wrapped();
                Ex::op(format!("{text} =~ {}", words[1]))
            }
            ("regex" | "text.regularexpressions.regex", "replace", 3) => {
                let text = self.expr(&args[0]).wrapped();
                // (A block that gives the same text for every match is that text, taken as written)
                if let Expr::ScriptBlock(block) = &args[2] {
                    return match constant_text(block) {
                        Some(with) => {
                            let with = self.expr(with).wrapped();
                            Ex::atom(format!("({text} | replace -r --text {} {with})", words[1]))
                        }
                        None => {
                            self.problem("[regex]::Replace() with a block that uses the match");
                            Ex::atom("null")
                        }
                    };
                }
                Ex::atom(format!("({text} | dotnet-call Regex.Replace 3 replace -r {} {})", words[1], words[2]))
            }
            ("net.webutility" | "web.httputility", "htmlencode", 1) => call("html-encode"),
            ("math", "round", 1) => call("round"),
            ("math", "round", 2) => Ex::atom(format!("(round {} {})", words[0], words[1])),
            ("math", "floor" | "ceiling" | "abs", 1) => Ex::atom(format!("(math {lower} {})", words[0])),
            ("math", "min" | "max", 2) => Ex::atom(format!("(math {lower} {} {})", words[0], words[1])),
            ("string", "isnullorempty", 1) => Ex::op(format!("(str {}) == \"\"", self.expr(&args[0]).wrapped())),
            ("string", "isnullorwhitespace", 1) => Ex::op(format!("(str {} | trim) == \"\"", self.expr(&args[0]).wrapped())),
            ("string", "join", 2) => Ex::atom(format!("({} | join {})", self.expr(&args[1]).wrapped(), words[0])),
            ("environment", "getenvironmentvariable", 1) => Ex::atom(format!("$env[{}]", self.expr(&args[0]).text)),
            _ => match self.more_static_method(&ty_key, &lower, args) {
                Some(ex) => ex,
                None => {
                    self.problem(format!("[{ty}]::{method}()"));
                    Ex::atom("null")
                }
            },
        }
    }

    fn method(&mut self, target: &Expr, method: &str, args: &[Expr]) -> Ex {
        // ($Host.UI.RawUI.ReadKey(): a key typed)
        if method.eq_ignore_ascii_case("ReadKey") && args.len() <= 1 && is_host_member(target, &["UI", "RawUI"]) {
            return Ex::atom("(ps-host --read-key)");
        }
        let lower = method.to_lowercase();
        if let Some(ex) = self.typed_method(target, &lower, args) {
            return ex;
        }
        let base = self.expr(target).wrapped();
        // (A method called on $null fails, as PowerShell's does: checked where the target could be null, which a
        // literal, a list or map made there and a method's result can't; ForEach and Where take $null)
        let maybe_null = may_be_null(target);
        // (dotnet-string's methods check it themselves, so a loop calling them pays for no check)
        let checked = matches!(
            (lower.as_str(), args.len()),
            ("substring", 1 | 2) | ("replace", 2) | ("padleft" | "padright", 1 | 2) | ("indexof", 2 | 3) | ("lastindexof", 2) | ("remove", 1 | 2) | ("insert", 2) | ("foreach" | "where", _)
        );
        // (A method only text has, which a list's items take by member enumeration, fails on an empty list too: it
        // has no item to take it, "Method invocation failed because [System.Object[]] does not contain a method named
        // 'Trim'")
        let text_only = matches!(
            (lower.as_str(), args.len()),
            ("trim" | "trimstart" | "trimend", _) | ("tolower" | "tolowerinvariant" | "toupper" | "toupperinvariant", 0) | ("startswith" | "endswith", 1 | 2) | ("split", _)
        );
        let base = match lower.as_str() {
            // (ForEach and Where on $null go over nothing, as PowerShell's do)
            "foreach" | "where" if maybe_null => format!("(list {})", as_arg(&base)),
            _ if text_only && (maybe_null || matches!(target, Expr::Array(_) | Expr::SubArray(_))) => format!("(dotnet-target --method {method} {})", as_arg(&base)),
            _ if maybe_null && !checked => format!("(dotnet-target {})", as_arg(&base)),
            _ => base,
        };
        let words: Vec<String> = args.iter().map(|a| self.word(a)).collect();
        let pipe = |command: &str| Ex::atom(format!("({base} | {command}{})", words.iter().map(|w| format!(" {w}")).collect::<String>()));
        match (lower.as_str(), args.len()) {
            ("trim", 0 | 1) => pipe("trim"),
            // (A PSCredential's NetworkCredential: its password as text)
            ("getnetworkcredential", 0) => Ex::atom(format!("(credential --network {base})")),
            ("trimstart", 0 | 1) => pipe("trim-start"),
            ("trimend", 0 | 1) => pipe("trim-end"),
            ("tolower" | "tolowerinvariant", 0) => pipe("lower"),
            ("toupper" | "toupperinvariant", 0) => pipe("upper"),
            ("contains", 1) => pipe("contains"),
            ("startswith" | "endswith", 1) => pipe(if lower == "startswith" { "starts-with" } else { "ends-with" }),
            ("startswith" | "endswith", 2) => {
                let ignore = literal_text(&args[1]).is_some_and(|t| t.to_lowercase().contains("ignorecase"))
                    || matches!(&args[1], Expr::Static(_, n) if n.to_lowercase().contains("ignorecase"));
                let command = if lower == "startswith" { "starts-with" } else { "ends-with" };
                Ex::atom(format!("({base} | {command}{} {})", if ignore { " -i" } else { "" }, words[0]))
            }
            ("replace", 2) => Ex::atom(format!("(dotnet-string Replace {} {})", as_arg(&base), words.join(" "))),
            // (A split is always a list, one part or many, as .Split() gives an array)
            ("split", 0 | 1) => Ex::atom(format!("({base} | split{} | list)", words.iter().map(|w| format!(" {w}")).collect::<String>())),
            ("split", 2) if matches!(&args[1], Expr::Static(_, n) if n.eq_ignore_ascii_case("RemoveEmptyEntries")) || literal_text(&args[1]).is_some_and(|t| t.eq_ignore_ascii_case("RemoveEmptyEntries")) => {
                Ex::atom(format!("({base} | split {} | where {{ $it != \"\" }} | list)", words[0]))
            }
            ("split", 2) if matches!(&args[1], Expr::Static(_, n) if n.eq_ignore_ascii_case("None")) => Ex::atom(format!("({base} | split {} | list)", words[0])),
            ("split", 2) if matches!(&args[1], Expr::Int(_)) => Ex::atom(format!("({base} | split --count {} {} | list)", words[1], words[0])),
            ("trim" | "trimstart" | "trimend", n) if n > 1 && args.iter().all(|a| literal_text(a).is_some()) => {
                let chars: String = args.iter().filter_map(literal_text).collect();
                let command = match lower.as_str() {
                    "trim" => "trim",
                    "trimstart" => "trim-start",
                    _ => "trim-end",
                };
                Ex::atom(format!("({base} | {command} {})", quote(&chars)))
            }
            ("foreach", 1) if matches!(args[0], Expr::ScriptBlock(_)) => {
                let Expr::ScriptBlock(block) = &args[0] else { unreachable!("matched") };
                let body = self.it_block(block);
                Ex::atom(format!("({base} | each {body})"))
            }
            ("where", 1) if matches!(args[0], Expr::ScriptBlock(_)) => {
                let Expr::ScriptBlock(block) = &args[0] else { unreachable!("matched") };
                let body = self.it_block(block);
                Ex::atom(format!("({base} | where {body} | list)"))
            }
            ("invoke" | "invokereturnasis", _) => Ex::atom(format!("(run {base}{})", args.iter().map(|a| format!(" {}", self.value_word(a))).collect::<String>())),
            ("gettype", 0) => Ex::atom(format!("(type-name --full {base})")),
            ("substring", 1 | 2) => Ex::atom(format!("(dotnet-string Substring {} {})", as_arg(&base), words.join(" "))),
            ("indexof", 1) => pipe("index-of"),
            ("tostring", 0) => Ex::atom(format!("(str {base})")),
            // (A format .NET can't read fails as its ToString throws)
            ("tostring", n @ (1 | 2)) if literal_text(&args[0]).is_some() => Ex::atom(format!("(dotnet-call Value.ToString {n} format {} {})", quote(&format!("{{0:{}}}", literal_text(&args[0]).unwrap_or_default())), as_arg(&base))),
            // (A culture given as the only argument changes nothing here: the invariant culture's text)
            ("tostring", 1) if matches!(&args[0], Expr::Static(..)) => Ex::atom(format!("(str {base})")),
            ("tostring", n @ (1 | 2)) => Ex::atom(format!("(dotnet-call Value.ToString {n} format (\"{{0:\" + {} + \"}}\") {})", self.expr(&args[0]).wrapped(), as_arg(&base))),
            ("padleft" | "padright", 1 | 2) => Ex::atom(format!("(dotnet-string {} {} {})", dotnet::method_name(&lower), as_arg(&base), words.join(" "))),
            ("equals", 1) => Ex::op(format!("{base} == {}", self.expr(&args[0]).wrapped())),
            // (A PowerShell map's keys ignore case)
            ("containskey", 1) => Ex::op(format!("{} ini {base}", self.expr(&args[0]).wrapped())),
            // (A map's entries, each with its Key (Name) and Value, as a hashtable's enumerator gives them)
            ("getenumerator", 0) => Ex::atom(format!("(entries {base})")),
            _ => match self.more_method(&base, &lower, &words, args) {
                Some(ex) => ex,
                None => {
                    self.problem(format!("the .{method}() method"));
                    Ex::atom("null")
                }
            },
        }
    }

    pub fn finish(mut self) -> (Vec<(usize, String)>, Vec<String>) {
        for (read, line, what) in std::mem::take(&mut self.leftovers) {
            if !read.get() && !self.problems.iter().any(|(l, w)| *l == line && *w == what) {
                self.problems.push((line, what));
            }
        }
        self.problems.sort_by_key(|(line, _)| *line);
        (self.problems, self.scripts)
    }
}

enum VarRef {
    Name(String),
    Expr(String),
}

fn parts_text(parts: &[StrPart]) -> String {
    parts.iter().map(|p| if let StrPart::Text(t) = p { t.as_str() } else { "" }).collect()
}

fn literal_of(value: &Value) -> Option<String> {
    match value {
        Value::Chain(chain) => match single_expr(chain)? {
            Expr::Var(v) if v.name.eq_ignore_ascii_case("true") => Some("true".into()),
            Expr::Var(v) if v.name.eq_ignore_ascii_case("false") => Some("false".into()),
            other => literal_text(other),
        },
        Value::Stmt(_) => None,
    }
}

/// The text a block gives, when it is only text that names neither `$_` nor `$args`.
fn constant_text(block: &Block) -> Option<&Expr> {
    let [S { kind: K::Chain(chain), .. }] = block.stmts.as_slice() else { return None };
    let expr = single_expr(chain)?;
    let Expr::Str { parts, .. } = expr else { return None };
    let names_match = parts.iter().any(|p| match p {
        StrPart::Var(v) => matches!(v.name.to_lowercase().as_str(), "_" | "psitem" | "args" | "matches"),
        StrPart::Sub(_) => true,
        StrPart::Text(_) => false,
    });
    if names_match { None } else { Some(expr) }
}

/// `$true` or `$false`, when that's what an expression is.
fn literal_bool(expr: &Expr) -> Option<bool> {
    match expr {
        Expr::Var(v) if v.scope.is_none() && v.name.eq_ignore_ascii_case("true") => Some(true),
        Expr::Var(v) if v.scope.is_none() && v.name.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}

/// Whether an expression reads a value without running anything: a variable, a literal, their members and indexes.
/// The .NET whole number type a cast's type names, as `int --of` takes it (None for Int64, which every whole number
/// here is), or None when it isn't one.
pub(super) fn whole_type(lower: &str) -> Option<Option<&'static str>> {
    Some(match lower.trim_start_matches("system.") {
        "long" | "int64" => None,
        "int" | "int32" => Some("int32"),
        "byte" => Some("byte"),
        "sbyte" => Some("sbyte"),
        "short" | "int16" => Some("int16"),
        "ushort" | "uint16" => Some("uint16"),
        "uint" | "uint32" => Some("uint32"),
        "ulong" | "uint64" => Some("uint64"),
        _ => return None,
    })
}

/// A value made a whole number of a .NET type, refused out of the type's range as PowerShell's cast refuses it.
pub(super) fn whole_cast(of: Option<&str>, text: &str) -> String {
    match of {
        Some(ty) => format!("(int --of {ty} {text})"),
        None => format!("(int {text})"),
    }
}

fn pure(expr: &Expr) -> bool {
    match expr {
        Expr::Var(_) | Expr::Int(_) | Expr::Float(_) => true,
        Expr::Str { parts, .. } | Expr::Bare(parts) => parts.iter().all(|p| !matches!(p, StrPart::Sub(_))),
        Expr::Member(inner, _) => pure(inner),
        Expr::Index(inner, at) => pure(inner) && pure(at),
        _ => false,
    }
}

/// Whether an expression is always true or false: a comparison, `-not`, `-and` and the like.
fn is_boolean(expr: &Expr) -> bool {
    match expr {
        Expr::Binary(_, op, _) => {
            let base = op.strip_prefix(['c', 'i']).filter(|rest| COMPARISON.contains(rest) && !matches!(op.as_str(), "in" | "is" | "isnot" | "contains")).unwrap_or(op);
            matches!(base, "eq" | "ne" | "gt" | "ge" | "lt" | "le" | "like" | "notlike" | "match" | "notmatch" | "contains" | "notcontains" | "in" | "notin" | "is" | "isnot" | "and" | "or" | "xor")
        }
        Expr::Unary(op, _) => op == "not",
        Expr::Var(v) => v.scope.is_none() && matches!(v.name.to_lowercase().as_str(), "true" | "false" | "iswindows" | "islinux" | "ismacos" | "?"),
        Expr::Invoke(_, method, _) => matches!(method.to_lowercase().as_str(), "contains" | "containskey" | "containsvalue" | "startswith" | "endswith" | "ismatch" | "equals"),
        Expr::StaticInvoke(_, method, _) => {
            matches!(method.to_lowercase().as_str(), "isnullorempty" | "isnullorwhitespace" | "exists" | "ismatch" | "isdigit" | "isletter" | "iswhitespace" | "isupper" | "islower" | "isletterordigit")
        }
        Expr::Cast(ty, _) => matches!(ty.to_lowercase().as_str(), "bool" | "boolean" | "system.boolean" | "switch"),
        Expr::Paren(value) => matches!(value.as_ref(), Value::Chain(chain) if single_expr(chain).is_some_and(is_boolean)),
        _ => false,
    }
}

/// Whether a function changes what a parameter holds, so it's passed by reference: a StringBuilder, which is text in
/// Proxy Terminal. Lists, maps and objects need not be, as they're shared with the function as PowerShell shares them
/// (and a function giving its parameter a new value doesn't change the caller's); a [ref] parameter is already one,
/// its .Value set where it refers.
fn passed_by_ref(param: &Param, body: &Block) -> bool {
    !param.switch && param.ty.as_deref().is_some_and(|t| t.to_lowercase().ends_with("stringbuilder")) && dotnet::mutates(body, &param.name)
}

/// A script block's parameters (its param block, after any comments) and the rest of it.
fn block_params(block: &Block) -> (Params, Block) {
    if let Some(at) = block.stmts.iter().position(|s| !matches!(s.kind, K::Comment(_)))
        && let K::Params(params) = &block.stmts[at].kind
    {
        let mut body = block.clone();
        body.stmts.remove(at);
        return (params.clone(), body);
    }
    (Params::default(), block.clone())
}

/// Whether a block sets a variable (one of its own, in PowerShell, when the block is run with `&`).
fn sets_variables(block: &Block) -> bool {
    block.stmts.iter().any(|s| match &s.kind {
        K::Assign { target, .. } => matches!(target, Expr::Var(_) | Expr::Array(_)),
        K::Chain(chain) => matches!(single_expr(chain), Some(Expr::Postfix(t, _) | Expr::Unary(_, t)) if matches!(t.as_ref(), Expr::Var(_))),
        K::If { clauses, otherwise } => clauses.iter().any(|(_, b)| sets_variables(b)) || otherwise.as_ref().is_some_and(sets_variables),
        K::Foreach { .. } | K::For { .. } => true,
        K::While { body, .. } | K::Do { body, .. } => sets_variables(body),
        K::Switch { cases, .. } => cases.iter().any(|(_, b)| sets_variables(b)),
        K::Try { body, catch, finally } => sets_variables(body) || [catch, finally].into_iter().flatten().any(sets_variables),
        K::Function { .. } | K::Params(_) => true,
        _ => false,
    })
}

/// Whether a block reads its own `$args` (not a function's or block's inside it).
fn reads_args(block: &Block) -> bool {
    block.stmts.iter().any(|s| stmt_reads_args(&s.kind))
}

fn stmt_reads_args(kind: &K) -> bool {
    match kind {
        K::Chain(c) | K::While { cond: c, .. } => chain_reads_args(c) || matches!(kind, K::While { body, .. } if reads_args(body)),
        K::Assign { target, value, .. } => expr_reads_args(target) || value_reads_args(value),
        K::If { clauses, otherwise } => clauses.iter().any(|(c, b)| chain_reads_args(c) || reads_args(b)) || otherwise.as_ref().is_some_and(reads_args),
        K::Foreach { items, body, .. } => chain_reads_args(items) || reads_args(body),
        K::For { init, cond, step, body } => {
            init.as_ref().is_some_and(|s| stmt_reads_args(&s.kind)) || cond.as_ref().is_some_and(chain_reads_args) || step.as_ref().is_some_and(|s| stmt_reads_args(&s.kind)) || reads_args(body)
        }
        K::Do { body, cond, .. } => reads_args(body) || chain_reads_args(cond),
        K::Switch { value, cases, .. } => chain_reads_args(value) || cases.iter().any(|(_, b)| reads_args(b)),
        K::Try { body, catch, finally } => reads_args(body) || [catch, finally].into_iter().flatten().any(reads_args),
        K::Throw(Some(c)) | K::Return(Some(c)) | K::Exit(Some(c)) => chain_reads_args(c),
        K::Phase(_, b) | K::Trap(b) => reads_args(b),
        _ => false,
    }
}

fn value_reads_args(value: &Value) -> bool {
    match value {
        Value::Chain(chain) => chain_reads_args(chain),
        Value::Stmt(s) => stmt_reads_args(&s.kind),
    }
}

fn chain_reads_args(chain: &Chain) -> bool {
    std::iter::once(&chain.first).chain(chain.rest.iter().map(|(_, p)| p)).any(|pipeline| {
        pipeline.elements.iter().any(|element| match element {
            Element::Expr(e, _) => expr_reads_args(e),
            Element::Command(c) => {
                c.args.iter().any(|a| matches!(a, Arg::Value(e) | Arg::Param(_, Some(e)) if expr_reads_args(e)))
                    || matches!(&c.call, Call::Amp(e) | Call::Dot(e) if expr_reads_args(e))
            }
        })
    })
}

/// A path written out in a script, its `$PSScriptRoot` left as that: `"$PSScriptRoot/a.ps1"`, or Join-Path's of one.
fn written_path(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Str { parts, .. } | Expr::Bare(parts) => parts
            .iter()
            .map(|part| match part {
                StrPart::Text(text) => Some(text.as_str()),
                StrPart::Var(v) if v.scope.is_none() && v.name.eq_ignore_ascii_case("psscriptroot") => Some("$PSScriptRoot"),
                _ => None,
            })
            .collect(),
        Expr::Var(v) if v.scope.is_none() && v.name.eq_ignore_ascii_case("psscriptroot") => Some("$PSScriptRoot".into()),
        Expr::Paren(value) => {
            let Value::Chain(chain) = &**value else { return None };
            let [Element::Command(command)] = chain.first.elements.as_slice() else { return None };
            let parts: Option<Vec<String>> = command.args.iter().map(|arg| if let Arg::Value(v) = arg { written_path(v) } else { None }).collect();
            match &command.call {
                Call::Name(name) if name.eq_ignore_ascii_case("join-path") && chain.rest.is_empty() => Some(parts?.join("/")),
                _ => None,
            }
        }
        _ => None,
    }
}

fn parts_read_args(parts: &[StrPart]) -> bool {
    parts.iter().any(|p| match p {
        StrPart::Var(v) => v.scope.is_none() && v.name.eq_ignore_ascii_case("args"),
        StrPart::Sub(b) => reads_args(b),
        StrPart::Text(_) => false,
    })
}

fn expr_reads_args(expr: &Expr) -> bool {
    match expr {
        Expr::Var(v) => v.scope.is_none() && v.name.eq_ignore_ascii_case("args"),
        Expr::Splat(name) => name.eq_ignore_ascii_case("args"),
        Expr::Str { parts, .. } | Expr::Bare(parts) => parts_read_args(parts),
        Expr::Array(items) | Expr::StaticInvoke(_, _, items) => items.iter().any(expr_reads_args),
        Expr::SubArray(b) | Expr::Sub(b) => reads_args(b),
        Expr::Paren(value) => value_reads_args(value),
        Expr::Hash { entries, .. } => entries.iter().any(|(k, v)| expr_reads_args(k) || value_reads_args(v)),
        Expr::Member(e, _) | Expr::Unary(_, e) | Expr::Postfix(e, _) | Expr::Cast(_, e) => expr_reads_args(e),
        Expr::Invoke(e, _, items) => expr_reads_args(e) || items.iter().any(expr_reads_args),
        Expr::Index(a, b) | Expr::Binary(a, _, b) => expr_reads_args(a) || expr_reads_args(b),
        Expr::Ternary(a, b, c) => [a, b, c].iter().any(|e| expr_reads_args(e)),
        Expr::ScriptBlock(_) | Expr::Int(_) | Expr::Float(_) | Expr::Static(..) | Expr::Type(_) => false,
    }
}

/// The expression a chain is, when it is only one.
fn single_expr(chain: &Chain) -> Option<&Expr> {
    if !chain.rest.is_empty() || chain.first.elements.len() != 1 {
        return None;
    }
    match &chain.first.elements[0] {
        Element::Expr(expr, redirects) if redirects.is_empty() => Some(expr),
        _ => None,
    }
}

/// A target that `.field` or `[i]` can follow straight on: a variable as it is, else in parentheses.
fn accessible(ex: Ex) -> String {
    if ex.prec >= 2 && (ex.text.starts_with('$') && !ex.text.contains(' ') || ex.text.starts_with('(')) { ex.text } else { format!("({})", ex.text) }
}

/// A property's name in Proxy Terminal: a file's by its own names, others as written.
/// Whether an expression is `$Host.UI.RawUI.<member>`.
fn is_host_raw_ui(expr: &Expr, member: &str) -> bool {
    is_host_member(expr, &["UI", "RawUI", member])
}

/// Whether an expression is `$Host` and these members of it in turn (`$Host.UI.RawUI`).
fn is_host_member(expr: &Expr, path: &[&str]) -> bool {
    match (expr, path.split_last()) {
        (Expr::Var(v), None) => v.name.eq_ignore_ascii_case("Host") && v.scope.is_none(),
        (Expr::Member(inner, name), Some((last, rest))) => name.eq_ignore_ascii_case(last) && is_host_member(inner, rest),
        _ => false,
    }
}

/// Whether a member's name can follow a `.` in Proxy Terminal: letters, digits and `_`, not starting with a digit
/// (`.204` is read by its name as text: 2026-12-11, `$responses.204` was translated to text Proxy Terminal can't read).
fn is_word(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn member_name(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "fullname" => "path".into(),
        "basename" => "stem".into(),
        "extension" => "ext".into(),
        "directoryname" => "dir".into(),
        "lastwritetime" => "modified".into(),
        "psiscontainer" => "is_dir".into(),
        "length" => "length".into(),
        "count" => "count".into(),
        "keys" => "keys".into(),
        "values" => "values".into(),
        "name" => "name".into(),
        _ => name.to_string(),
    }
}

/// A function's name as Proxy Terminal's: letters, digits, `_` and `-`, others made `_` (PowerShell's may have `.`).
fn function_name(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect()
}

/// A field's name as a command's word: Proxy Terminal's name for it, or in quotes when it isn't a word.
fn field_word(name: &str) -> String {
    if bare_safe(name) { member_name(name) } else { quote(name) }
}

/// A type's name to look up its members by: in small letters, without `System.`.
fn type_key(ty: &str) -> String {
    ty.to_lowercase().trim_start_matches("system.").to_string()
}

/// Whether an expression is the location: `$PWD` or `(Get-Location)`.
fn is_location(expr: &Expr) -> bool {
    match expr {
        Expr::Var(v) => v.name.eq_ignore_ascii_case("PWD"),
        Expr::Paren(value) => match value.as_ref() {
            Value::Chain(chain) => {
                chain.rest.is_empty()
                    && matches!(chain.first.elements.as_slice(), [Element::Command(Command { call: Call::Name(n), args, .. })] if args.is_empty() && matches!(n.to_lowercase().as_str(), "get-location" | "gl" | "pwd"))
            }
            Value::Stmt(_) => false,
        },
        _ => false,
    }
}

/// Whether an expression gives a path as Resolve-Path's objects (whose .Path is the path itself: Get-Location's and
/// $PWD's are PathInfo objects of their own).
fn returns_path(expr: &Expr) -> bool {
    match expr {
        Expr::Paren(value) => match value.as_ref() {
            Value::Chain(chain) => matches!(chain.first.elements.last(), Some(Element::Command(Command { call: Call::Name(n), .. })) if matches!(n.to_lowercase().as_str(), "resolve-path" | "rvpa")),
            Value::Stmt(_) => false,
        },
        _ => false,
    }
}

/// Whether a block (not counting loops inside it) has `continue` (or `break` too, unless `only_continue`).
/// An ErrorAction's name, in lower case, from its name or its number (2026-12-10: `-EA 0`, SilentlyContinue by number,
/// still wrote the error).
fn error_action(text: &str) -> String {
    match text.trim() {
        "0" => "silentlycontinue".into(),
        "1" => "stop".into(),
        "2" => "continue".into(),
        "3" => "inquire".into(),
        "4" => "ignore".into(),
        other => other.to_lowercase(),
    }
}

fn has_loop_jump(block: &Block, only_continue: bool) -> bool {
    block.stmts.iter().any(|s| match &s.kind {
        K::Continue => true,
        K::Break => !only_continue,
        K::If { clauses, otherwise } => {
            clauses.iter().any(|(_, b)| has_loop_jump(b, only_continue)) || otherwise.as_ref().is_some_and(|b| has_loop_jump(b, only_continue))
        }
        K::Try { body, catch, finally } => {
            has_loop_jump(body, only_continue) || [catch, finally].into_iter().flatten().any(|b| has_loop_jump(b, only_continue))
        }
        _ => false,
    })
}

/// Whether a block assigns to the variable.
fn assigns(block: &Block, name: &str) -> bool {
    block.stmts.iter().any(|s| match &s.kind {
        K::Assign { target: Expr::Var(v), .. } => v.name.eq_ignore_ascii_case(name),
        K::Chain(chain) => matches!(single_expr(chain), Some(Expr::Postfix(t, _) | Expr::Unary(_, t)) if matches!(t.as_ref(), Expr::Var(v) if v.name.eq_ignore_ascii_case(name))),
        K::If { clauses, otherwise } => clauses.iter().any(|(_, b)| assigns(b, name)) || otherwise.as_ref().is_some_and(|b| assigns(b, name)),
        K::Foreach { body, .. } | K::While { body, .. } | K::Do { body, .. } => assigns(body, name),
        _ => false,
    })
}

/// A value line with `true` or `false` where a command would start (the line's start, or after `&&` or `||`)
/// written as a comparison giving it, since there `true` and `false` are commands. Text in quotes is left alone.
fn literal_bools_as_values(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut quote: Option<char> = None;
    let mut at_start = true;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            out.push(c);
            if c == '\\' && q == '"' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            at_start = false;
            out.push(c);
            i += 1;
            continue;
        }
        if at_start {
            let rest: String = chars[i..].iter().collect();
            let mut replaced = false;
            for (word, value) in [("true", "(1 == 1)"), ("false", "(1 == 0)")] {
                if let Some(after) = rest.strip_prefix(word)
                    && after.chars().next().is_none_or(|n| n == ' ' || n == ')')
                {
                    out.push_str(value);
                    i += word.len();
                    replaced = true;
                    break;
                }
            }
            at_start = false;
            if replaced {
                continue;
            }
        }
        if (c == '&' || c == '|') && chars.get(i + 1) == Some(&c) {
            out.push(c);
            out.push(c);
            i += 2;
            while chars.get(i) == Some(&' ') {
                out.push(' ');
                i += 1;
            }
            at_start = true;
            continue;
        }
        if c == '(' {
            out.push(c);
            i += 1;
            at_start = true;
            continue;
        }
        if c != ' ' {
            at_start = false;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Whether a regular expression starts by setting its own flags (`(?i)`, `(?-i)`, `(?im)`), not with a group.
fn starts_with_flags(pattern: &str) -> bool {
    let Some(rest) = pattern.strip_prefix("(?") else { return false };
    let flags: String = rest.chars().take_while(|c| c.is_ascii_alphabetic() || *c == '-').collect();
    !flags.is_empty() && rest[flags.len()..].starts_with(')')
}

/// A condition's text as `!` takes it.
fn wrap_cond(cond: &str) -> String {
    if cond.starts_with('(') && cond.ends_with(')') || cond.starts_with('$') && !cond.contains(' ') { cond.to_string() } else { format!("({cond})") }
}

/// Marks a statement with its line in the PowerShell, which `unmark` takes out once the whole script is written.
const MARK: char = '\u{E000}';

fn marked(line: usize, text: String) -> String {
    if line == 0 { text } else { format!("{MARK}{line}{MARK}{text}") }
}

/// Statements' text without their marks, for a script kept as text (a job's), which `unmark` can't reach once quoted.
fn without_marks(text: String) -> String {
    unmark(&text).map_or(text, |(clean, _)| clean)
}

/// The translation without its marks, and for each of its lines the PowerShell line it came from (so an error names
/// the line written, not the translation's: a Publish's failure named a line past the script's end, 2026-12-10). None
/// when a mark isn't one `marked` wrote (a line number between two), as the text taken out could change what the
/// translation runs.
pub fn unmark(text: &str) -> Option<(String, Vec<usize>)> {
    let mut clean = String::with_capacity(text.len());
    let mut lines = Vec::new();
    let mut last = 0;
    for line in text.split_inclusive('\n') {
        let mut first = None;
        let mut parts = line.split(MARK);
        clean.push_str(parts.next().unwrap_or_default());
        while let Some(number) = parts.next() {
            let rest = parts.next()?;
            if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            first = first.or(number.parse().ok());
            clean.push_str(rest);
        }
        last = first.unwrap_or(last);
        lines.push(last);
    }
    Some((clean, lines))
}
