//! Runs Proxy Terminal's language: statements, pipelines of built-in commands, functions, scripts and programs,
//! variables, and the environment programs get.

use crate::ast::*;
use crate::builtins;
use crate::system::{Input, Output, SharedWriter, Spawn, System};
use crate::value::{Map, Value, compare, equals, owned};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// How running a statement ended, when it didn't simply finish.
#[derive(Debug, Clone, PartialEq)]
pub enum Flow {
    /// A built-in command failed: said, and the script carries on unless it was told to stop at failures
    Fail(String),
    /// The script stops (a `throw`, or a failure it was told to stop at), unless a `try` catches it
    Error(String),
    /// Ctrl+C, or the job running it stopped: the script stops, and no `catch` takes it (a `finally` still runs), so a
    /// `try` in a loop can't keep it going
    Interrupted,
    Break,
    Continue,
    Return(Value),
    Exit(i32),
}

pub type Res<T> = Result<T, Flow>;

/// What an interrupted script says it stopped with.
pub const INTERRUPTED: &str = "Interrupted";

/// A built-in command's failure.
pub fn fail<T>(message: impl Into<String>) -> Res<T> {
    Err(Flow::Fail(message.into()))
}

/// Where a statement's output goes.
pub enum Out {
    /// Shown on the shell's output
    Print,
    /// Kept as values, for a variable, a condition or the next command
    Capture(Vec<Value>),
    Discard,
    /// Written to a file as text: in a translated script as PowerShell's Out-File writes values, shown as on an output
    /// 80 characters wide, its formatting kept from value to value
    File(std::fs::File, Option<Box<crate::ps_format::Formatting>>),
    /// Each value sent down the rest of its pipeline as it comes, so a long command's output shows as it's written
    Stream(Box<Stream>),
}

/// The rest of a pipeline that a command's values go down one at a time, and where its output goes.
pub struct Stream {
    rest: Pipeline,
    inner: Out,
    /// The first error the rest of the pipeline stopped with, after which nothing more is sent down it
    error: Option<Flow>,
}

/// The shell's own output or errors.
#[derive(Clone)]
pub enum Term {
    /// The process's own, which programs started share
    Process,
    Writer(SharedWriter),
}

impl Term {
    fn write(&self, bytes: &[u8]) {
        match self {
            Term::Process => {
                let mut out = std::io::stdout().lock();
                let _ = out.write_all(bytes);
                let _ = out.flush();
            }
            Term::Writer(writer) => {
                let mut writer = writer.clone();
                let _ = writer.write_all(bytes);
                let _ = writer.flush();
            }
        }
    }

    /// Whether colors written to it as output are seen: not when it goes to a file or another program. (A writer's
    /// owner says whether it takes them, with the config's `color`)
    fn output_takes_color(&self) -> bool {
        use std::io::IsTerminal;
        !matches!(self, Term::Process) || std::io::stdout().is_terminal()
    }

    /// The same for what's written to it as errors.
    fn errors_take_color(&self) -> bool {
        use std::io::IsTerminal;
        !matches!(self, Term::Process) || std::io::stderr().is_terminal()
    }

    fn write_err(&self, bytes: &[u8]) {
        match self {
            Term::Process => {
                let mut err = std::io::stderr().lock();
                let _ = err.write_all(bytes);
                let _ = err.flush();
            }
            other => other.write(bytes),
        }
    }

    fn output(&self) -> Output {
        match self {
            Term::Process => Output::Inherit,
            Term::Writer(writer) => Output::Shared(writer.clone()),
        }
    }
}

/// What a shell starts with.
pub struct Config {
    pub system: Arc<dyn System>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub stdout: Term,
    pub stderr: Term,
    /// Whether programs read the process's own input (a terminal), or none
    pub stdin: bool,
    /// Errors are shown in red (the process's own only on a terminal: in a file they're plain)
    pub color: bool,
}

impl Config {
    /// The process's own environment, folder, output and programs.
    pub fn this_process() -> Self {
        Self {
            system: Arc::new(crate::system::RealSystem),
            env: std::env::vars().collect(),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            stdout: Term::Process,
            stderr: Term::Process,
            stdin: true,
            color: std::env::var_os("NO_COLOR").is_none(),
        }
    }
}

#[derive(Default, Clone, Copy)]
pub struct Options {
    /// `set -e`: stop at any failing command
    pub errexit: bool,
    /// `set stop-on-error`: stop at a failing built-in command
    pub stop_on_error: bool,
}

/// The parameter `-name` or `--name` (or `-name:value`) names: by its name in any case, its dashes or not, or another of
/// its names; in a translated script also by the name the translation changed, or the start of one that only it has, as
/// PowerShell finds them. More than one is the error PowerShell gives.
fn param_named(params: &[Param], text: &str, powershell: bool) -> Result<Option<usize>, String> {
    let Some(name) = text.strip_prefix("--").or_else(|| text.strip_prefix('-')) else { return Ok(None) };
    let name = name.split(':').next().unwrap_or(name);
    let whole = params
        .iter()
        .position(|p| p.name.eq_ignore_ascii_case(name) || p.name.replace('-', "").eq_ignore_ascii_case(&name.replace('-', "")))
        // (A name the translation changed, `$Env` as ps_env, is given as the script wrote it: 2026-12-15, a script's
        // `-Env prod` went to no parameter)
        .or_else(|| powershell.then(|| crate::translate::own_variable(name)).and_then(|own| params.iter().position(|p| p.name == own)))
        .or_else(|| params.iter().position(|p| p.aliases.iter().any(|a| a.eq_ignore_ascii_case(name))));
    if whole.is_some() || !powershell || text.starts_with("--") || !name.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        return Ok(whole);
    }
    let start = name.to_lowercase();
    let own = |p: &Param| crate::translate::written_name(&p.name).to_lowercase();
    let found: Vec<usize> = (0..params.len()).filter(|i| own(&params[*i]).starts_with(&start) || params[*i].aliases.iter().any(|a| a.to_lowercase().starts_with(&start))).collect();
    match found.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(*one)),
        more => Err(ambiguous(name, more.iter().map(|i| crate::translate::written_name(&params[*i].name)))),
    }
}

/// PowerShell's error for a parameter given twice.
fn specified_twice(name: &str) -> String {
    format!(
        "Cannot bind parameter because parameter '{}' is specified more than once. To provide multiple values to parameters that can accept multiple values, use the array syntax. For example, \"-parameter value1,value2,value3\".",
        crate::translate::written_name(name)
    )
}

/// PowerShell's error for a parameter's name that more than one starts with.
fn ambiguous<'a>(name: &str, matches: impl Iterator<Item = &'a str>) -> String {
    let matches: Vec<String> = matches.map(|name| format!("-{name}")).collect();
    format!("Parameter cannot be processed because the parameter name '{name}' is ambiguous. Possible matches include: {}.", matches.join(" "))
}

/// A parameter PowerShell gives every function with [CmdletBinding()], by its name, its short name or the start only it
/// has, and whether it takes a value. More than one is the error PowerShell gives.
fn common_parameter(name: &str) -> Result<Option<(&'static str, bool)>, String> {
    const COMMON: &[(&str, &str, bool)] = &[
        ("Verbose", "vb", false),
        ("Debug", "db", false),
        ("WhatIf", "wi", false),
        ("Confirm", "cf", false),
        ("ErrorAction", "ea", true),
        ("ErrorVariable", "ev", true),
        ("WarningAction", "wa", true),
        ("WarningVariable", "wv", true),
        ("InformationAction", "infa", true),
        ("InformationVariable", "iv", true),
        ("OutVariable", "ov", true),
        ("OutBuffer", "ob", true),
        ("PipelineVariable", "pv", true),
        ("ProgressAction", "proga", true),
    ];
    if let Some((long, _, takes)) = COMMON.iter().find(|(long, short, _)| long.eq_ignore_ascii_case(name) || short.eq_ignore_ascii_case(name)) {
        return Ok(Some((long, *takes)));
    }
    let start = name.to_lowercase();
    // (-WhatIf and -Confirm are only a function's that says it supports them)
    let found: Vec<_> = COMMON.iter().filter(|(long, ..)| !matches!(*long, "WhatIf" | "Confirm") && long.to_lowercase().starts_with(&start)).collect();
    match found.as_slice() {
        [] => Ok(None),
        [(long, _, takes)] => Ok(Some((long, *takes))),
        more => Err(ambiguous(name, more.iter().map(|(long, ..)| *long))),
    }
}

/// A script being run: its file and arguments.
struct Frame {
    path: Option<PathBuf>,
    /// For a translated script, the PowerShell line each of its lines came from
    lines: Option<LineMap>,
    args: Vec<Value>,
    /// Which of `args` were written as parameters' names
    named: Vec<bool>,
    /// Whether it was started by its program's arguments, not called by a script
    started: bool,
    /// The script's own scope, which `script name = …` sets (PowerShell's `$script:`)
    scope: usize,
}

/// Where a command's errors go.
#[derive(Clone, Copy, PartialEq)]
enum ErrTo {
    Term,
    Null,
    Out,
}

/// How deep functions and scripts may call each other.
const MOST_CALLS: usize = 200;
/// The most items a range makes.
const MOST_RANGE: i64 = 10_000_000;
/// The longest text `*` repeats one to (a gigabyte), past which it's an error rather than all the memory there is.
const MOST_TEXT: usize = 1 << 30;

pub struct Shell {
    scopes: Vec<HashMap<String, Value>>,
    functions: HashMap<String, Rc<FnDef>>,
    env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub dirs: Vec<PathBuf>,
    pub status: i32,
    pub options: Options,
    /// The scripts already said to have something that can't be translated
    said: HashSet<String>,
    pub system: Arc<dyn System>,
    pub stdout: Term,
    pub stderr: Term,
    pub stdin: bool,
    color: bool,
    frames: Vec<Frame>,
    calls: usize,
    /// Where errors go that aren't redirected: a block, function or script run with `2>&1` or `2> /dev/null` sends
    /// every program's and command's errors in it there, as PowerShell's redirect of a script block does
    errs: ErrTo,
    /// Whether the last command run was a program's, which `set -e` stops a PowerShell script on (as
    /// $PSNativeCommandUseErrorActionPreference does), where a command's own failure stops it only with stop-on-error
    last_program: bool,
    /// The error a catch last caught, and the line it was raised on: thrown again, it names that line, as a
    /// PowerShell trap's `break` does (2026-12-10: a Publish's failure named its trap's line)
    caught: Option<(String, usize)>,
    /// The status a web server answered a failed `fetch` with, which a catch gives as `$errorstatus`
    pub(crate) error_status: Option<i64>,
    /// The line of the statement running, for errors
    line: usize,
    /// How many `try` blocks (or Pester tests) are running, which a translated script's missing command stops, as
    /// PowerShell's statement-stopping errors stop a try
    trying: usize,
    /// How many tries were running when this command's errors began going nowhere (`2>$null`): a translated
    /// script's statement-ending error there (a .NET method's exception, a failed cast) ends its statement only,
    /// as PowerShell writes it to the error stream and goes on
    quiet_trying: usize,
    /// The error a `throw` (or a stop at an error) raised, which ends the script even where errors go nowhere
    terminating: Option<String>,
    /// Set when the user presses Ctrl+C: loops and the next statement stop
    pub interrupted: Arc<AtomicBool>,
    /// What ends the programs this shell waits for, when it's a job's: set when the job is stopped or let go. (A
    /// foreground program has none: Ctrl+C reaches it from the terminal, and one that takes Ctrl+C itself runs on)
    pub cancel: Option<crate::system::Cancel>,
    /// Lines typed at the prompt, for `history`
    pub history: Vec<String>,
    /// The file `transcript start` keeps what the shell writes in, until `transcript stop`
    pub transcript: Option<std::fs::File>,
    /// The PowerShell modules loaded for their commands
    loaded_modules: Vec<PathBuf>,
    /// Programs `start` started, by id, for their exit codes and kept output
    pub running: HashMap<u32, Box<dyn crate::system::Running>>,
    /// How a translated PowerShell script's output is shown: its open table
    pub ps_format: crate::ps_format::Formatting,
    /// The aliases a translated PowerShell script made (Set-Alias), by name, with the command each names and its
    /// options (None, ReadOnly, AllScope)
    pub ps_aliases: Vec<(String, String, String)>,
    /// The jobs started (Start-Job, Start-ThreadJob), and the id the next one is given
    pub jobs: Vec<crate::builtins::Job>,
    pub next_job_id: u32,
    /// The Pester run going on (Invoke-Pester): the tests found, the one running, and its mocks
    #[cfg(feature = "pester")]
    pub(crate) pester: Option<Box<crate::pester::Runner>>,
}

impl Shell {
    pub fn new(config: Config) -> Self {
        let mut global = HashMap::new();
        global.insert("exitcode".to_string(), Value::Int(0));
        Self {
            scopes: vec![global],
            functions: HashMap::new(),
            env: config.env,
            cwd: config.cwd,
            dirs: Vec::new(),
            status: 0,
            options: Options::default(),
            said: HashSet::new(),
            system: config.system,
            stdout: config.stdout,
            stderr: config.stderr,
            stdin: config.stdin,
            color: config.color,
            frames: vec![Frame { path: None, lines: None, args: Vec::new(), named: Vec::new(), started: false, scope: 0 }],
            calls: 0,
            errs: ErrTo::Term,
            last_program: false,
            caught: None,
            error_status: None,
            line: 0,
            trying: 0,
            quiet_trying: 0,
            terminating: None,
            interrupted: Arc::new(AtomicBool::new(false)),
            cancel: None,
            history: Vec::new(),
            transcript: None,
            loaded_modules: Vec::new(),
            running: HashMap::new(),
            // (Tables' headers in color only where the shell shows colors, as PowerShell's are only on its screen)
            ps_format: {
                let mut formatting = crate::ps_format::Formatting::default();
                formatting.plain = !config.color;
                formatting
            },
            ps_aliases: Vec::new(),
            jobs: Vec::new(),
            next_job_id: 1,
            #[cfg(feature = "pester")]
            pester: None,
        }
    }

    /// A program to run here: in this folder, with this environment, ended when this shell's programs are cancelled.
    pub fn spawn(&self, program: String, args: Vec<String>) -> Spawn {
        let args = if HOSTED.with(std::cell::Cell::get) { hosted_args(&program, args, std::env::current_exe().ok()) } else { args };
        Spawn { program, args, cwd: self.cwd.clone(), env: self.env.clone(), cancel: self.cancel.clone() }
    }

    // The environment

    pub fn env_var(&self, name: &str) -> Option<&str> {
        let any_case = self.env_names_any_case();
        self.env.iter().find(|(k, _)| same_env_name(any_case, k, name)).map(|(_, v)| v.as_str())
    }

    pub fn set_env(&mut self, name: &str, value: String) {
        let any_case = self.env_names_any_case();
        match self.env.iter_mut().find(|(k, _)| same_env_name(any_case, k, name)) {
            Some(entry) => entry.1 = value,
            None => self.env.push((name.to_string(), value)),
        }
    }

    pub fn remove_env(&mut self, name: &str) {
        let any_case = self.env_names_any_case();
        self.env.retain(|(k, _)| !same_env_name(any_case, k, name));
    }

    /// Whether environment variable names match in any case: on Windows, as its environment reads them; by the
    /// computer the shell runs on, not the one proxsh was built for.
    fn env_names_any_case(&self) -> bool {
        self.system.os() == "windows"
    }

    pub fn env(&self) -> &[(String, String)] {
        &self.env
    }

    /// The home folder: `HOME`, or `USERPROFILE` on Windows.
    pub fn home(&self) -> Option<PathBuf> {
        self.env_var("HOME").or_else(|| self.env_var("USERPROFILE")).filter(|h| !h.is_empty()).map(PathBuf::from)
    }

    /// The temporary folder: TMPDIR's, TEMP's or TMP's, else the computer's own.
    pub fn temp_folder(&self) -> String {
        ["TMPDIR", "TEMP", "TMP"].iter().find_map(|n| self.env_var(n).filter(|v| !v.is_empty()).map(String::from)).unwrap_or_else(|| self.system.temp_folder())
    }

    /// A path as written, from the shell's folder, with `~` as home.
    /// The drive a translated PowerShell script's path names that this computer doesn't have: `C:` on Linux and
    /// macOS, where PowerShell has only its own drives (Env:, Temp: ...) and fails with "Cannot find drive".
    pub fn missing_drive(&self, text: &str) -> Option<String> {
        if !crate::value::powershell_text() || self.system.os() == "windows" {
            return None;
        }
        // (A drive the computer running proxsh has holds its real folders, as its temp folder: 2026-12-11, the tests
        // playing Linux on Windows were refused their own C: folders)
        if host_drive(text) {
            return None;
        }
        let (drive, _) = text.split_once(':')?;
        let named = drive.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && drive.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let own = ["alias", "env", "function", "temp", "variable"].iter().any(|d| d.eq_ignore_ascii_case(drive));
        (named && !own).then(|| drive.to_string())
    }

    pub fn path(&self, text: &str) -> PathBuf {
        // (A PowerShell script's `\` divides folders on every system, as PowerShell reads `.\` and `dir\file` on Linux
        // and macOS too: 2026-12-10, `Get-ChildItem -Path .\` looked for a file named `.\`)
        let unix_ps;
        let text = if !cfg!(windows) && crate::value::powershell_text() && text.contains('\\') {
            unix_ps = text.replace('\\', "/");
            unix_ps.as_str()
        } else {
            text
        };
        let expanded = match text.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\') => match self.home() {
                Some(home) => home.join(rest.trim_start_matches(['/', '\\'])),
                None => PathBuf::from(text),
            },
            _ => PathBuf::from(text),
        };
        if text == "/dev/null" {
            return expanded;
        }
        let joined = self.cwd.join(expanded);
        normalize(&joined)
    }

    // Variables

    pub fn get_var(&self, name: &str) -> Value {
        match name {
            "?" => return Value::Int(self.status as i64),
            "env" => {
                let mut map = Map::new();
                for (k, v) in &self.env {
                    map.insert(k.clone(), Value::Str(v.clone()));
                }
                return Value::map(map);
            }
            "os" => return Value::Str(self.system.os().into()),
            "pid" => return Value::Int(i64::from(self.system.pid())),
            "arch" => return Value::Str(arch_name().into()),
            "scriptpath" | "0" => {
                return self.script_path().map(|p| Value::Str(crate::value::path_text(&p))).unwrap_or(Value::Null);
            }
            "scriptdir" => {
                return match self.script_path() {
                    Some(p) => Value::Str(p.parent().map(crate::value::path_text).unwrap_or_default()),
                    None => Value::Str(crate::value::path_text(&self.cwd)),
                };
            }
            "HOME" if self.env_var("HOME").is_none() => {
                return self.home().map(|h| Value::Str(crate::value::path_text(&h))).unwrap_or(Value::Null);
            }
            _ => {}
        }
        if let Some(n) = name.parse::<usize>().ok().filter(|n| *n > 0) {
            return self.frames.last().and_then(|f| f.args.get(n - 1).cloned()).unwrap_or(Value::Null);
        }
        for scope in self.scopes.iter().rev() {
            if let Some(value) = scope.get(name) {
                return value.clone();
            }
        }
        if name == "args" {
            let Some(frame) = self.frames.last() else { return Value::list(Vec::new()) };
            // (A script with no parameters is given them all, a name and its value apart, as bind leaves them)
            return match crate::value::powershell_text() {
                true => args_value(frame.args.iter().cloned().zip(frame.named.iter().copied().chain(std::iter::repeat(false))).flat_map(|(value, named)| left_apart(value, named)).collect(), frame.started),
                false => Value::list(frame.args.clone()),
            };
        }
        self.env_var(name).map(|v| Value::Str(v.to_string())).unwrap_or(Value::Null)
    }

    /// Sets a variable in the innermost scope (a function's, or the script's).
    pub fn set_var(&mut self, name: &str, value: Value) {
        let scope = if name == "exitcode" { 0 } else { self.scopes.len() - 1 };
        put(&mut self.scopes[scope], name, value);
    }

    /// The scope a variable is in (the innermost that has it), or the innermost when none has it, for a reference.
    pub fn scope_of(&self, name: &str) -> usize {
        (0..self.scopes.len()).rev().find(|&i| self.scopes[i].contains_key(name)).unwrap_or(self.scopes.len() - 1)
    }

    /// A variable in a given scope (from a reference), else as `$name` reads it.
    pub fn get_in(&self, scope: usize, name: &str) -> Value {
        match self.scopes.get(scope).and_then(|s| s.get(name)) {
            Some(value) => value.clone(),
            None => self.get_var(name),
        }
    }

    /// Sets a variable in a given scope (from a reference), when that scope is still there.
    pub fn set_in(&mut self, scope: usize, name: &str, value: Value) {
        match self.scopes.get_mut(scope) {
            Some(held) => put(held, name, value),
            None => self.set_var_anywhere(name, value),
        }
    }

    /// Sets a variable where it is (the innermost scope that has it), else in the innermost scope, as `let` does.
    pub fn set_var_anywhere(&mut self, name: &str, value: Value) {
        let scope = (0..self.scopes.len()).rev().find(|&i| self.scopes[i].contains_key(name)).unwrap_or(self.scopes.len() - 1);
        self.scopes[scope].insert(name.to_string(), value);
    }

    /// Sets a variable (`=`) or adds to it (`+=`) where it is (the innermost scope that has it), else in the innermost
    /// scope, or the part of it `path` names (its keys and indexes), changing a list or map in place, as a .NET
    /// collection's Add changes it for every scope holding it (and in a translated script for every copy).
    pub fn change_var(&mut self, name: &str, path: &[Value], op: AssignOp, value: Value) -> Res<()> {
        let scope = (0..self.scopes.len()).rev().find(|&i| self.scopes[i].contains_key(name)).unwrap_or(self.scopes.len() - 1);
        let mut current = self.scopes[scope].get_mut(name).map(std::mem::take).unwrap_or(Value::Null);
        let result = set_path(&mut current, path, op, value, Change::InPlace);
        put(&mut self.scopes[scope], name, current);
        result
    }

    pub fn set_global(&mut self, name: &str, value: Value) {
        self.scopes[0].insert(name.to_string(), value);
    }

    /// Whether a variable is set in any scope (null counts), as PowerShell's Get-Variable finds one.
    pub fn has_var(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.contains_key(name))
    }

    /// Whether a variable is set in the innermost scope (a function's own, or the script's).
    pub fn has_local(&self, name: &str) -> bool {
        self.scopes.last().is_some_and(|s| s.contains_key(name))
    }

    /// Whether a variable is set in the outermost scope.
    pub fn has_global(&self, name: &str) -> bool {
        self.scopes[0].contains_key(name)
    }

    /// A variable of the outermost scope.
    pub fn get_global(&self, name: &str) -> Value {
        self.scopes[0].get(name).cloned().unwrap_or(Value::Null)
    }

    fn script_path(&self) -> Option<PathBuf> {
        self.frames.iter().rev().find_map(|f| f.path.clone())
    }

    // Output

    pub fn emit(&mut self, out: &mut Out, value: Value) {
        match out {
            Out::Capture(values) => values.push(value),
            Out::Stream(stream) => {
                if stream.error.is_some() {
                    return;
                }
                // (A PowerShell command's list goes on as its items)
                let items = match value {
                    Value::List(items) if crate::value::powershell_text() => owned(items).values,
                    other => vec![other],
                };
                let Stream { rest, inner, error } = &mut **stream;
                for item in items {
                    if let Err(flow) = self.run_stages(rest, 0, Some(vec![item]), inner) {
                        *error = Some(flow);
                        break;
                    }
                }
            }
            Out::Discard => {}
            Out::Print => {
                let mut lines = Vec::new();
                // (A translated PowerShell script shows its values as PowerShell does: objects as tables and the like)
                if crate::value::powershell_text() {
                    self.ps_format.windows = self.system.os() == "windows";
                    self.ps_format.width = self.screen_width();
                    lines = self.ps_format.lines(&value);
                } else {
                    value.display_lines(&mut lines);
                }
                for line in lines {
                    // (PowerShell ends every value's text with a line end, text that ends its own line too)
                    let line = if crate::value::powershell_text() { line + "\n" } else { with_line_end(line) };
                    self.stdout.write(line.as_bytes());
                    self.keep(&line);
                }
            }
            Out::File(file, Some(formatting)) => {
                formatting.windows = self.system.os() == "windows";
                for line in formatting.lines(&value) {
                    let _ = file.write_all(format!("{line}\n").as_bytes());
                }
            }
            Out::File(file, None) => {
                let mut lines = Vec::new();
                value.display_lines(&mut lines);
                for line in lines {
                    let _ = file.write_all(with_line_end(line).as_bytes());
                }
            }
        }
    }

    /// Writes text straight to the shell's output, as `print` does.
    /// How wide the screen the shell writes to is: its terminal's width, or 80 when its output isn't a terminal (or is
    /// a writer of the program building the shell in), as PowerShell's is then.
    pub fn screen_width(&self) -> usize {
        use std::io::IsTerminal;
        match self.stdout {
            Term::Process if std::io::stdout().is_terminal() => crate::term::width(),
            _ => 80,
        }
    }

    pub fn write_out(&self, text: &str) {
        self.stdout.write(text.as_bytes());
        self.keep(text);
    }

    /// Whether what `print` writes keeps the color it was given, and what `eprint` writes.
    pub(crate) fn prints_color(&self, errors: bool) -> bool {
        if errors { self.stderr.errors_take_color() } else { self.stdout.output_takes_color() }
    }

    /// Writes an error line, in red when the shell shows colors and its errors go where colors are seen.
    pub fn write_err(&self, text: &str) {
        let line = if self.color && self.stderr.errors_take_color() { format!("\x1b[31m{text}\x1b[0m\n") } else { format!("{text}\n") };
        self.stderr.write_err(line.as_bytes());
        self.keep(&format!("{text}\n"));
    }

    pub fn write_err_raw(&self, text: &str) {
        self.stderr.write_err(text.as_bytes());
        self.keep(text);
    }

    /// Adds text to the transcript, when one is kept, without its colors.
    fn keep(&self, text: &str) {
        if let Some(mut file) = self.transcript.as_ref() {
            let plain = crate::builtins::strip_colors(text);
            let _ = file.write_all(plain.as_bytes());
        }
    }

    /// Whether a `try` is running what runs now, or the script stops at errors: a .NET method's failure then stops it
    /// where a catch takes it, as PowerShell's exception does (else it's said and the script goes on).
    pub(crate) fn stops_at_errors(&self) -> bool {
        self.trying > 0 || self.options.stop_on_error
    }

    /// Stops with `Flow::Interrupted` once Ctrl+C was pressed (or the job stopped), clearing it as it's seen.
    pub(crate) fn check_interrupt(&self) -> Res<()> {
        // (Read first: a write for every statement would cost each one)
        if self.interrupted.load(Ordering::Relaxed) && self.interrupted.swap(false, Ordering::SeqCst) {
            return Err(Flow::Interrupted);
        }
        Ok(())
    }

    // Running whole scripts and lines

    /// Runs text as a script at the top level, saying any error, and gives its exit code.
    pub fn run_source(&mut self, source: &str) -> i32 {
        match crate::parser::parse(source) {
            Ok(block) => self.run_top(&block),
            Err(error) => {
                self.write_err(&format!("proxsh: {error}"));
                2
            }
        }
    }

    /// Runs a parsed script at the top level: an uncaught error is said, and `exit` ends it.
    pub fn run_top(&mut self, block: &Block) -> i32 {
        let mut out = Out::Print;
        match self.run_block(block, &mut out) {
            Ok(()) => self.status,
            Err(flow) => self.finish(flow),
        }
    }

    /// The line PowerShell leaves after the tables and lists it showed, once the script ends.
    pub fn end_formatting(&mut self) {
        let plain = self.ps_format.plain;
        if std::mem::take(&mut self.ps_format).pending_blank {
            self.write_out("\n");
        }
        self.ps_format.plain = plain;
    }

    fn finish(&mut self, flow: Flow) -> i32 {
        match flow {
            Flow::Exit(code) => code,
            Flow::Interrupted => self.finish(Flow::Error(INTERRUPTED.into())),
            Flow::Error(message) | Flow::Fail(message) => {
                let place = match self.script_path() {
                    Some(path) => {
                        let map = self.frames.iter().rev().find(|f| f.path.is_some()).and_then(|f| f.lines.clone());
                        format!(" ({}, line {})", path.display(), source_line(map.as_deref().map(Vec::as_slice), self.line))
                    }
                    None if self.line > 1 => format!(" (line {})", self.line),
                    None => String::new(),
                };
                self.write_err(&format!("Error: {message}{place}"));
                self.status = 1;
                1
            }
            Flow::Return(_) => self.status,
            Flow::Break | Flow::Continue => {
                self.write_err("Error: break or continue outside a loop");
                1
            }
        }
    }

    /// The arguments `$args`, `$1` ... give, as values, as a job's are given them.
    pub fn set_arg_values(&mut self, args: Vec<Value>) {
        if let Some(frame) = self.frames.last_mut() {
            frame.args = args;
        }
    }

    /// The arguments `$args`, `$1` ... give, as a script's are.
    pub fn set_args(&mut self, args: Vec<String>) {
        if let Some(frame) = self.frames.last_mut() {
            frame.args = args.into_iter().map(Value::Str).collect();
        }
    }

    /// Runs a line typed at the prompt in the outermost scope: an error is said and the prompt carries on; `exit`
    /// gives its code.
    pub fn run_interactive(&mut self, block: &Block) -> Option<i32> {
        let mut out = Out::Print;
        match self.run_block(block, &mut out) {
            Ok(()) => None,
            Err(Flow::Exit(code)) => Some(code),
            Err(flow) => {
                self.finish(flow);
                None
            }
        }
    }

    /// Runs a script file (`.proxsh`, or `.ps1` translated) as the program's own, with these arguments.
    pub fn run_file(&mut self, path: &Path, args: Vec<String>) -> i32 {
        self.run_file_as(path, args, is_powershell(path))
    }

    /// Runs a script file as `run_file` does, read as PowerShell (translated) when `powershell`, whatever its name
    /// ends with, as `pwsh -File` runs a file GitHub Actions wrote without one; else as Proxy Terminal's language.
    pub fn run_file_as(&mut self, path: &Path, args: Vec<String>, powershell: bool) -> i32 {
        // (Whole, so $scriptdir is its folder however it was named)
        let whole = normalize(&self.cwd.join(path));
        let path = whole.as_path();
        let Script { block, lines, powershell } = match self.ready(path, powershell) {
            Ok(Ready::Script(loaded)) => loaded,
            Ok(Ready::Pwsh(pwsh)) => {
                let mut rest = vec!["-File".to_string(), crate::value::path_text(path)];
                rest.extend(args);
                return self.pwsh_instead(pwsh, rest);
            }
            // (A PowerShell script exits as `pwsh -File` does: 64 when there's no such file, 1 when it can't be read)
            Err(message) => {
                self.write_err(&format!("proxsh: {message}"));
                return match powershell {
                    true if !path.is_file() => 64,
                    true => 1,
                    false => 2,
                };
            }
        };
        let scope = self.scopes.len() - 1;
        let named = args.iter().map(|arg| names_parameter(arg)).collect();
        self.frames.push(Frame { path: Some(path.to_path_buf()), lines, args: args.into_iter().map(Value::Str).collect(), named, started: true, scope });
        let was = crate::value::set_powershell_text(powershell);
        let mut out = Out::Print;
        let code = match self.run_block(&block, &mut out) {
            // (A PowerShell script that ends without `exit` exits 0, as `pwsh -File` does, whatever its last command
            // did: its programs' codes are $LASTEXITCODE, not the script's)
            Ok(()) | Err(Flow::Return(_)) if powershell => 0,
            Ok(()) => self.status,
            Err(flow) => self.finish(flow),
        };
        self.end_formatting();
        crate::value::set_powershell_text(was);
        self.frames.pop();
        code
    }

    /// Runs a script in this scope (as `source` does), its own path and arguments known to it as a script's are.
    pub fn source_file(&mut self, path: &Path, args: Vec<Value>, out: &mut Out) -> Res<()> {
        let named = args.iter().map(|arg| matches!(arg, Value::Str(text) if names_parameter(text))).collect();
        self.source_named(path, args, named, out)
    }

    /// A script to run as part of this one, which PowerShell can't: what in it can't be translated is said, and it runs
    /// as far as it can be.
    fn load_sourced(&mut self, path: &Path) -> Result<Script, String> {
        if is_powershell(path)
            && let Ok(text) = read_script(path)
            && let Err(refused) = crate::translate::powershell(&text)
            && self.said.insert(crate::value::path_text(path))
        {
            let problems: String = problem_lines(&refused, None).iter().map(|problem| format!("\n  {problem}")).collect();
            self.write_err(&format!("proxsh: {} can't be fully converted from PowerShell:{problems}\nproxsh: it's dot-sourced into a script already running, which pwsh can't take over, so it runs only as far as it can be converted.", path.display()));
        }
        load_script(path)
    }

    /// Runs a script as `source_file` does, knowing which arguments were written as parameters' names.
    fn source_named(&mut self, path: &Path, args: Vec<Value>, named: Vec<bool>, out: &mut Out) -> Res<()> {
        let Script { block, lines, powershell } = self.load_sourced(path).map_err(Flow::Fail)?;
        // (Sourced, it runs in its caller's scope: its script scope is the caller's)
        let scope = self.frames.last().map_or(0, |f| f.scope);
        self.frames.push(Frame { path: Some(path.to_path_buf()), lines, args, named, started: false, scope });
        let was = crate::value::set_powershell_text(powershell);
        let result = match self.run_block(&block, out) {
            Err(Flow::Return(_)) => Ok(()),
            other => other,
        };
        crate::value::set_powershell_text(was);
        self.frames.pop();
        result
    }

    // Statements

    pub fn run_block(&mut self, block: &Block, out: &mut Out) -> Res<()> {
        for stmt in &block.stmts {
            self.check_interrupt()?;
            self.line = stmt.line;
            match self.run_stmt(stmt, out) {
                Err(Flow::Error(message)) if self.ends_statement_only(&message) => self.status = 1,
                other => other?,
            }
        }
        Ok(())
    }

    /// Whether an error ends only the statement it's in: in a translated script, inside a command whose errors go
    /// nowhere (`& { ... } 2>$null`), outside any try begun in it, when it isn't a `throw` or a stop, as PowerShell
    /// sends a statement-ending error to the error stream and goes on.
    fn ends_statement_only(&self, message: &str) -> bool {
        crate::value::powershell_text()
            && self.errs == ErrTo::Null
            && self.trying == self.quiet_trying
            && !self.options.stop_on_error
            && self.terminating.as_deref() != Some(message)
    }

    fn run_stmt(&mut self, stmt: &Stmt, out: &mut Out) -> Res<()> {
        match &stmt.kind {
            StmtKind::Chain(chain) => {
                let (ok, last_ran) = self.run_chain(chain, out)?;
                // (In PowerShell, only a program's exit code stops it: a command that failed, silenced or not, stops
                // it only by $ErrorActionPreference)
                let stops = !crate::value::powershell_text() || self.last_program;
                if !ok && stops && self.status != 0 && self.options.errexit && last_ran == chain.rest.len() && !chain_negates(chain, last_ran) {
                    return Err(Flow::Error(format!("a command failed with exit code {}", self.status)));
                }
                Ok(())
            }
            StmtKind::Let { target, op, value, global, script } => {
                let (value, _) = self.chain_value(value)?;
                let scope = if *script { Some(self.frames.last().map_or(0, |f| f.scope).min(self.scopes.len() - 1)) } else { global.then_some(0) };
                self.assign(target, *op, value, scope)?;
                self.status = 0;
                Ok(())
            }
            StmtKind::Export { name, value } => {
                let text = match value {
                    Some(word) => self.word_text(word)?,
                    None => self.get_var(name).to_text(),
                };
                self.set_env(name, text);
                self.status = 0;
                Ok(())
            }
            StmtKind::Unset(names) => {
                for name in names {
                    for scope in &mut self.scopes {
                        scope.remove(name);
                    }
                    self.remove_env(name);
                }
                Ok(())
            }
            StmtKind::If { branches, otherwise } => {
                for (cond, body) in branches {
                    if self.condition(cond)? {
                        return self.run_block(body, out);
                    }
                }
                match otherwise {
                    Some(body) => self.run_block(body, out),
                    // (No branch ran: the `if` succeeded, as a shell's does, not failed by its last condition, which
                    // made every script ending in `if $exitcode { exit $exitcode }` exit 1, 2026-12-10)
                    None => {
                        self.status = 0;
                        Ok(())
                    }
                }
            }
            StmtKind::For { var, items, body } => {
                let (items, _) = self.chain_value(items)?;
                for item in items.into_items() {
                    self.check_interrupt()?;
                    self.set_var(var, item);
                    match self.run_block(body, out) {
                        Err(Flow::Break) => break,
                        Err(Flow::Continue) | Ok(()) => {}
                        Err(other) => return Err(other),
                    }
                }
                Ok(())
            }
            StmtKind::While { cond, body } => {
                // (Its status is its body's last, or success when the body never ran, not the condition that ended it)
                let mut status = 0;
                while self.condition(cond)? {
                    self.check_interrupt()?;
                    let ran = self.run_block(body, out);
                    status = self.status;
                    match ran {
                        Err(Flow::Break) => return Ok(()),
                        Err(Flow::Continue) | Ok(()) => {}
                        Err(other) => return Err(other),
                    }
                }
                self.status = status;
                Ok(())
            }
            StmtKind::Loop { body } => loop {
                self.check_interrupt()?;
                match self.run_block(body, out) {
                    Err(Flow::Break) => return Ok(()),
                    Err(Flow::Continue) | Ok(()) => {}
                    Err(other) => return Err(other),
                }
            },
            StmtKind::Switch { value, ignore_case, cases, default } => {
                let (value, _) = self.chain_value(value)?;
                let value = if *ignore_case { fold_case(value) } else { value };
                for (matches, body) in cases {
                    for candidate in matches {
                        let candidate = self.eval(candidate)?;
                        let candidate = if *ignore_case { fold_case(candidate) } else { candidate };
                        if equals(&value, &candidate) {
                            return self.run_block(body, out);
                        }
                    }
                }
                match default {
                    Some(body) => self.run_block(body, out),
                    None => {
                        self.status = 0;
                        Ok(())
                    }
                }
            }
            StmtKind::Fn(def) => {
                self.functions.insert(def.name.clone(), def.clone());
                Ok(())
            }
            StmtKind::Params(params) => {
                let (args, named, started) = self.frames.last().map(|f| (f.args.clone(), f.named.clone(), f.started)).unwrap_or_default();
                let named = crate::value::powershell_text().then_some(named.as_slice());
                let rest = self.bind(params, args, named, "the script")?;
                self.set_var("args", args_value(rest, started));
                Ok(())
            }
            StmtKind::Try { body, catch, finally } => {
                self.error_status = None;
                self.trying += 1;
                let result = self.run_block(body, out);
                self.trying -= 1;
                let result = match result {
                    Err(Flow::Error(message)) | Err(Flow::Fail(message)) => match catch {
                        Some((name, handler)) => {
                            self.terminating = None;
                            self.caught = Some((message.clone(), self.line));
                            // (A failed fetch's status, as PowerShell's $_.Exception.Response.StatusCode)
                            let status = self.error_status.take().map_or(Value::Null, Value::Int);
                            self.set_var("errorstatus", status);
                            self.set_var(name, Value::Str(message));
                            self.run_block(handler, out)
                        }
                        None => Err(Flow::Error(message)),
                    },
                    other => other,
                };
                match finally {
                    Some(block) => {
                        self.run_block(block, out)?;
                        result
                    }
                    None => result,
                }
            }
            StmtKind::Throw(chain) => {
                let (value, _) = self.chain_value(chain)?;
                let text = value.to_text();
                if let Some((caught, line)) = &self.caught
                    && *caught == text
                {
                    self.line = *line;
                }
                let text = if text.is_empty() { "Stopped by throw".to_string() } else { text };
                self.terminating = Some(text.clone());
                Err(Flow::Error(text))
            }
            StmtKind::Return(value) => {
                let value = match value {
                    Some(chain) => self.chain_value(chain)?.0,
                    None => Value::Null,
                };
                Err(Flow::Return(value))
            }
            StmtKind::Exit(code) => {
                let code = match code {
                    Some(chain) => {
                        let (value, _) = self.chain_value(chain)?;
                        match value.as_int() {
                            Some(n) => n as i32,
                            None => return Err(Flow::Error(format!("exit needs a number, not '{}'", value.to_text()))),
                        }
                    }
                    None => self.status,
                };
                Err(Flow::Exit(code))
            }
            StmtKind::Break => Err(Flow::Break),
            StmtKind::Continue => Err(Flow::Continue),
        }
    }

    fn assign(&mut self, target: &Target, op: AssignOp, value: Value, scope: Option<usize>) -> Res<()> {
        // Which scope holds it: a change to part of a value changes it where it is, as PowerShell's objects do
        let scope = if let Some(scope) = scope {
            scope
        } else if target.name == "exitcode" {
            0
        } else if target.path.is_empty() {
            self.scopes.len() - 1
        } else {
            (0..self.scopes.len()).rev().find(|&i| self.scopes[i].contains_key(&target.name)).unwrap_or(self.scopes.len() - 1)
        };
        let mut indexes = Vec::new();
        for accessor in &target.path {
            indexes.push(match accessor {
                Accessor::Field(name) => Value::Str(name.clone()),
                Accessor::Index(expr) => self.eval(expr)?,
            });
        }
        // (The value is taken from its scope to be changed in place, not copied, when that's where it's written back:
        // adding to a long list is then quick)
        let held_here = (0..self.scopes.len()).rev().find(|&i| self.scopes[i].contains_key(&target.name)) == Some(scope);
        let current = if op == AssignOp::Set && target.path.is_empty() {
            Value::Null
        } else if held_here {
            self.scopes[scope].get_mut(&target.name).map(std::mem::take).unwrap_or(Value::Null)
        } else {
            self.get_var(&target.name)
        };
        let mut root = current;
        let result = set_path(&mut root, &indexes, op, value, Change::Let);
        // (Put back even when the change failed, as it was taken out to be changed)
        if result.is_ok() || held_here {
            put(&mut self.scopes[scope], &target.name, root);
        }
        result
    }

    /// A chain that is one expression and nothing else: its expression.
    fn lone_expr(chain: &Chain) -> Option<&Expr> {
        match (chain.rest.is_empty(), chain.first.negate, chain.first.stages.as_slice()) {
            (true, false, [Stage::Expr(expr)]) => Some(expr),
            _ => None,
        }
    }

    fn condition(&mut self, chain: &Chain) -> Res<bool> {
        // (An expression decides by its value, with no output to keep)
        if let Some(expr) = Self::lone_expr(chain) {
            let ok = self.eval(expr)?.truthy();
            self.status = if ok { 0 } else { 1 };
            return Ok(ok);
        }
        let mut out = Out::Capture(Vec::new());
        let (ok, _) = self.for_value(|shell| shell.run_chain(chain, &mut out))?;
        Ok(ok)
    }

    /// A chain's value (its output: one value as itself, several as a list) and whether it succeeded.
    /// The value is the output of the pipeline that ran last: `(exists x) || "default"` is "default" when it fails.
    /// Runs what gives a value (a variable's, a condition's, a string's part): errors sent to the output around it
    /// go to the terminal instead, so `let json = cargo metadata` in a block run with `2>&1` holds only cargo's
    /// output, as PowerShell keeps a program's errors out of what's assigned.
    fn for_value<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        let errs = self.errs;
        if errs == ErrTo::Out {
            self.errs = ErrTo::Term;
        }
        let result = run(self);
        self.errs = errs;
        result
    }

    pub fn chain_value(&mut self, chain: &Chain) -> Res<(Value, bool)> {
        if let Some(expr) = Self::lone_expr(chain) {
            let value = self.eval(expr)?;
            let ok = value.truthy();
            self.status = if ok { 0 } else { 1 };
            return Ok((value, ok));
        }
        let take = |shell: &mut Self, pipeline: &Pipeline| -> Res<(Value, bool)> {
            let mut out = Out::Capture(Vec::new());
            let ok = shell.for_value(|shell| shell.run_pipeline(pipeline, &mut out))?;
            let Out::Capture(values) = out else { unreachable!("captured") };
            Ok((collapse(values), ok))
        };
        let (mut value, mut ok) = take(self, &chain.first)?;
        for (op, pipeline) in &chain.rest {
            if (*op == ChainOp::And) == ok {
                (value, ok) = take(self, pipeline)?;
            }
        }
        Ok((value, ok))
    }

    /// Runs a chain, giving whether it succeeded and which of its pipelines ran last. A value in a chain (`$x > 2
    /// && ...`) is output only when it is the last part run, so a test's true or false isn't shown with the rest.
    fn run_chain(&mut self, chain: &Chain, out: &mut Out) -> Res<(bool, usize)> {
        if chain.rest.is_empty() {
            return Ok((self.run_pipeline(&chain.first, out)?, 0));
        }
        let mut held: Option<Vec<Value>> = None;
        let run = |shell: &mut Self, pipeline: &Pipeline, out: &mut Out, held: &mut Option<Vec<Value>>| -> Res<bool> {
            *held = None;
            if matches!(pipeline.stages.as_slice(), [Stage::Expr(_)]) {
                let mut captured = Out::Capture(Vec::new());
                let ok = shell.run_pipeline(pipeline, &mut captured)?;
                let Out::Capture(values) = captured else { unreachable!("captured") };
                *held = Some(values);
                Ok(ok)
            } else {
                shell.run_pipeline(pipeline, out)
            }
        };
        let mut ok = run(self, &chain.first, out, &mut held)?;
        let mut last = 0;
        for (i, (op, pipeline)) in chain.rest.iter().enumerate() {
            let go = match op {
                ChainOp::And => ok,
                ChainOp::Or => !ok,
            };
            if go {
                ok = run(self, pipeline, out, &mut held)?;
                last = i + 1;
            }
        }
        // (A list a line gives puts out its items, as PowerShell's output does, so a function's lines make one list)
        for value in held.unwrap_or_default() {
            match value {
                Value::List(items) => owned(items).into_iter().for_each(|item| self.emit(out, item)),
                other => self.emit(out, other),
            }
        }
        Ok((ok, last))
    }

    // Pipelines

    fn run_pipeline(&mut self, pipeline: &Pipeline, out: &mut Out) -> Res<bool> {
        self.run_stages(pipeline, 0, None, out)
    }

    /// Runs a pipeline's stages from `i`, given what the stage before put out.
    fn run_stages(&mut self, pipeline: &Pipeline, mut i: usize, mut input: Option<Vec<Value>>, out: &mut Out) -> Res<bool> {
        let count = pipeline.stages.len();
        let mut ok = true;
        // (An earlier command that failed, and whether it was a program's: PowerShell's $? is False after a pipeline
        // any of whose commands failed, not only its last, 2026-12-10)
        let mut earlier_failed: Option<bool> = None;
        while i < count {
            match &pipeline.stages[i] {
                Stage::Expr(expr) => {
                    // (A command in parentheses that puts out nothing puts out nothing, as in PowerShell, not one null:
                    // a function's `(save ...)` line made its output a list with a null before its value, 2026-12-10)
                    let (value, nothing) = match expr {
                        Expr::Sub(block) => {
                            let mut captured = Out::Capture(Vec::new());
                            self.for_value(|shell| shell.run_block(block, &mut captured))?;
                            let Out::Capture(values) = captured else { unreachable!("captured") };
                            let nothing = values.is_empty();
                            (collapse(values), nothing)
                        }
                        _ => (self.eval(expr)?, false),
                    };
                    ok = value.truthy();
                    // (In PowerShell a value put out succeeds, whatever it is: $? stays True after $false)
                    self.status = if ok || crate::value::powershell_text() { 0 } else { 1 };
                    if i + 1 == count {
                        if !nothing {
                            self.emit(out, value);
                        }
                    } else if matches!(value, Value::Null) && crate::value::powershell_text() && Self::holds_value(expr) && !Self::drops_nulls(&pipeline.stages[i + 1]) {
                        // (2026-12-10: PowerShell pipes a variable, field or index holding $null on as one $null,
                        // where a command putting out nothing, `@()` or `$()` pipe nothing; `$x | ForEach-Object`
                        // with $x null ran nothing)
                        input = Some(vec![Value::Null]);
                    } else {
                        input = Some(value.into_items());
                    }
                    i += 1;
                }
                Stage::Command(_) => {
                    // A run of programs is started together, piped to each other; anything else runs on its own
                    let mut resolved = Vec::new();
                    let mut j = i;
                    while j < count {
                        let Stage::Command(command) = &pipeline.stages[j] else { break };
                        let target = self.resolve(command)?;
                        let program = matches!(target, Target2::Program(_));
                        if !resolved.is_empty() && !program {
                            break;
                        }
                        resolved.push((command, target));
                        j += 1;
                        if !program {
                            break;
                        }
                    }
                    let last = j == count;
                    // (A command of the shell's own followed only by `each`es sends each value on as it comes, as
                    // PowerShell's pipeline does: a Publish's long test run showed nothing until it ended, 2026-12-10)
                    if !last
                        && resolved.len() == 1
                        && !matches!(resolved[0].1, Target2::Program(_))
                        && self.function("each").is_none()
                        && pipeline.stages[j..].iter().all(|s| matches!(s, Stage::Command(c) if Self::per_item(c)))
                    {
                        let (command, target) = resolved.pop().expect("one");
                        let taken = std::mem::replace(out, Out::Discard);
                        let rest = Pipeline { negate: false, stages: pipeline.stages[j..].to_vec() };
                        let mut streaming = Out::Stream(Box::new(Stream { rest, inner: taken, error: None }));
                        let ran = self.run_internal(command, target, input.take(), &mut streaming);
                        let Out::Stream(stream) = streaming else { unreachable!("streamed") };
                        *out = stream.inner;
                        if let Some(flow) = stream.error {
                            return Err(flow);
                        }
                        // (The pipeline succeeds as its last command did, and in PowerShell fails when any did)
                        let ok = ran?;
                        if !ok && crate::value::powershell_text() {
                            self.status = 1;
                            return Ok(false);
                        }
                        self.status = 0;
                        return Ok(true);
                    }
                    let mut captured = Out::Capture(Vec::new());
                    let stage_out: &mut Out = if last { out } else { &mut captured };
                    let ran = if resolved.len() == 1 && !matches!(resolved[0].1, Target2::Program(_)) {
                        let (command, target) = resolved.pop().expect("one");
                        self.run_internal(command, target, input.take(), stage_out)
                    } else {
                        self.run_programs(resolved, input.take(), stage_out)
                    };
                    ok = match ran {
                        Ok(ok) => ok,
                        // (What a stage put out before it stopped still goes down the pipeline, as PowerShell's does
                        // as it goes: a failed test run's output was lost from Publish's log, 2026-12-10)
                        Err(stop) => {
                            if let Out::Capture(values) = captured
                                && !values.is_empty()
                            {
                                let _ = self.run_stages(pipeline, j, Some(values), out);
                            }
                            return Err(stop);
                        }
                    };
                    if !last {
                        let Out::Capture(values) = captured else { unreachable!("captured") };
                        input = Some(values);
                        if !ok && earlier_failed.is_none() {
                            earlier_failed = Some(self.last_program);
                        }
                    }
                    i = j;
                }
            }
        }
        if let Some(program) = earlier_failed
            && ok
            && crate::value::powershell_text()
        {
            ok = false;
            self.status = 1;
            self.last_program = program;
        }
        if pipeline.negate {
            ok = !ok;
            self.status = if ok { 0 } else { 1 };
        }
        Ok(ok)
    }

    /// Whether an expression is a value held (a variable, or a field or item of a value), which PowerShell pipes on
    /// as one `$null` when it's null; not a command's output, nor `$input` (an enumerator, empty when nothing came).
    fn holds_value(expr: &Expr) -> bool {
        match expr {
            Expr::Var(var) => var.name != "input",
            Expr::Access(..) => true,
            _ => false,
        }
    }

    /// Whether a stage is one whose PowerShell cmdlet leaves `$null` out (Select-Object's -First, -Last, -Skip and
    /// -ExpandProperty, and Sort-Object), which the translation also uses where nulls are kept (a list's Insert and
    /// Sort, ForEach-Object's member), so the null isn't sent.
    fn drops_nulls(stage: &Stage) -> bool {
        let Stage::Command(command) = stage else { return false };
        matches!(command.name.parts.as_slice(), [WordPart::Text { text, .. }] if matches!(text.as_str(), "first" | "last" | "skip" | "sort" | "get")) && !command.program
    }

    /// Whether a command works on each value by itself, so values can go to it one at a time: `each` with a block.
    fn per_item(command: &Command) -> bool {
        let named = matches!(command.name.parts.as_slice(), [WordPart::Text { text, .. }] if text == "each");
        named && command.args.len() == 1 && command.redirects.is_empty() && !command.program
    }

    /// The PowerShell script a command's name names with `.ps1` added: by its path when it has one, else on the PATH.
    pub fn ps1_named(&self, name: &str, path_text: &str) -> Option<PathBuf> {
        let script = format!("{name}.ps1");
        if name.contains('/') || name.contains('\\') {
            let path = self.path(&script);
            return path.is_file().then_some(path);
        }
        self.system.find(&script, path_text, &self.cwd).map(PathBuf::from)
    }

    /// What a command's name names.
    fn resolve(&mut self, command: &Command) -> Res<Target2> {
        let name = self.word_text(&command.name)?;
        if !command.program {
            // (A program a Pester test mocks is the mock, as a function of its name)
            #[cfg(feature = "pester")]
            if self.function(&name).is_none()
                && let Some(def) = crate::pester::mocked_program(self, &name)
            {
                return Ok(Target2::Function(def));
            }
            if let Some(def) = self.function(&name) {
                return Ok(Target2::Function(def));
            }
            if let Some(builtin) = builtins::find(&name) {
                return Ok(Target2::Builtin(name, builtin));
            }
        } else if name.eq_ignore_ascii_case("kill")
            && crate::value::powershell_text()
            && self.system.os() == "windows"
            && let Some(builtin) = builtins::find("kill")
        {
            // (PowerShell's `kill` is the computer's program on Linux and macOS, and Stop-Process on Windows)
            return Ok(Target2::Builtin("kill".into(), builtin));
        }
        let lower = name.to_lowercase();
        let path_text = self.env_var("PATH").unwrap_or_default().to_string();
        if lower.ends_with(".proxsh") || lower.ends_with(".ps1") {
            let path = if name.contains('/') || name.contains('\\') {
                Some(self.path(&name))
            } else {
                self.system.find(&name, &path_text, &self.cwd).map(PathBuf::from).or_else(|| {
                    let here = self.cwd.join(&name);
                    here.is_file().then_some(here)
                })
            };
            return match path {
                Some(path) if path.is_file() => Ok(Target2::Script(path)),
                _ => Ok(Target2::Missing(name)),
            };
        }
        match self.system.find(&name, &path_text, &self.cwd) {
            Some(program) if program.to_lowercase().ends_with(".ps1") => Ok(Target2::Script(PathBuf::from(program))),
            Some(program) => Ok(Target2::Program(program)),
            // (A translated script's command named without .ps1 is the script of that name, as PowerShell finds
            // `./tools/build` for tools/build.ps1, or build.ps1 on the PATH)
            None if crate::value::powershell_text() && !lower.ends_with(".ps1") && self.ps1_named(&name, &path_text).is_some() => {
                Ok(Target2::Script(self.ps1_named(&name, &path_text).unwrap_or_default()))
            }
            None if !command.program && self.autoload(&name) => match self.function(&name) {
                Some(def) => Ok(Target2::Function(def)),
                None => Ok(Target2::Missing(name)),
            },
            None => Ok(Target2::Missing(name)),
        }
    }

    /// A function by its name, or by its name in any case (as PowerShell's are found).
    pub fn function(&self, name: &str) -> Option<Rc<FnDef>> {
        self.functions.get(name).cloned().or_else(|| self.functions.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, d)| d.clone()))
    }

    /// Loads the PowerShell module (from the PSModulePath's folders) that defines a function of this name, as
    /// PowerShell loads a module the first time one of its commands is used. Whether one did.
    pub fn autoload(&mut self, name: &str) -> bool {
        if !name.contains('-') {
            return false;
        }
        // (Its folders divided as the computer the shell runs on divides them, as ps-modules reads them)
        let separator = self.system.path_style().list_separator();
        let roots: Vec<PathBuf> = self.env_var("PSModulePath").unwrap_or_default().split(separator).filter(|p| !p.is_empty()).map(PathBuf::from).collect();
        let wanted = format!("function {}", name.to_lowercase());
        for root in roots {
            let Ok(modules) = std::fs::read_dir(&root) else { continue };
            for module in modules.flatten() {
                let mut files: Vec<PathBuf> = Vec::new();
                for dir in std::iter::once(module.path()).chain(std::fs::read_dir(module.path()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir())) {
                    files.extend(std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("psm1"))));
                }
                for file in files {
                    if self.loaded_modules.contains(&file) {
                        continue;
                    }
                    let Ok(text) = std::fs::read_to_string(&file) else { continue };
                    if !text.to_lowercase().contains(&wanted) {
                        continue;
                    }
                    self.loaded_modules.push(file.clone());
                    let mut out = Out::Discard;
                    if self.source_file(&file, Vec::new(), &mut out).is_ok() {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Runs a built-in command, function or script, with its redirections.
    fn run_internal(&mut self, command: &Command, target: Target2, input: Option<Vec<Value>>, out: &mut Out) -> Res<bool> {
        let (args, bare) = self.marked_args(&command.args)?;
        // (A built-in command's words; run and source pass on what a splat gives whole, for what they run)
        let (args, bare) = match &target {
            Target2::Builtin(name, _) if !matches!(name.as_str(), "run" | "run-own" | "source") => plain_words(args, bare),
            _ => (args, bare),
        };
        let redirects = self.redirects(command)?;
        let input = match &redirects.stdin {
            Some(path) => Some(read_input_file(path)?),
            None => input,
        };
        let mut file_out;
        let out: &mut Out = match &redirects.stdout {
            Some((path, append)) if path == Path::new("/dev/null") => {
                let _ = append;
                file_out = Out::Discard;
                &mut file_out
            }
            Some((path, append)) => {
                // (A translated script's values are written as PowerShell shows them, objects as tables)
                let formatting = crate::value::powershell_text().then(|| {
                    let mut formatting = crate::ps_format::Formatting::default();
                    formatting.plain = true;
                    Box::new(formatting)
                });
                file_out = Out::File(open_output(path, *append)?, formatting);
                &mut file_out
            }
            None => out,
        };
        let name = match &target {
            Target2::Builtin(name, _) => name.clone(),
            Target2::Function(def) => def.name.clone(),
            Target2::Script(path) => crate::value::path_text(path),
            Target2::Missing(name) => name.clone(),
            Target2::Program(p) => p.clone(),
        };
        // (What runs inside it sends its errors where this command's go)
        let errs = self.errs;
        let quiet_trying = self.quiet_trying;
        if redirects.stderr_file.is_none() {
            // (Errors going nowhere from here: the tries begun inside it are the ones that take its errors first)
            if redirects.stderr == ErrTo::Null && errs != ErrTo::Null {
                self.quiet_trying = self.trying;
            }
            self.errs = redirects.stderr;
        }
        let result = match target {
            Target2::Builtin(name, run) => {
                // (A built-in command succeeds unless it says otherwise, as exists does)
                self.status = 0;
                let (args, bare) = if matches!(name.as_str(), "run" | "run-own" | "source") { (args, bare) } else { plain_words(args, bare) };
                builtins::invoke(self, run, builtins::Call { name, args, bare, input }, out)
            }
            Target2::Function(def) => self.call_function(&def, args, &bare, input, out),
            Target2::Script(path) => self.call_script(&path, args, bare, out),
            Target2::Missing(name) => {
                self.errs = errs;
                self.status = 127;
                // (In a try, a translated script's missing command stops it, as PowerShell's does, 2026-12-10: a
                // Pester test calling a missing command passed)
                if self.trying > 0 && crate::value::powershell_text() {
                    return Err(Flow::Error(not_recognized(&name)));
                }
                let message = format!("{name}: command not found");
                return self.failed(&name, message, &redirects, out, 127);
            }
            Target2::Program(_) => unreachable!("programs run together"),
        };
        self.errs = errs;
        self.quiet_trying = quiet_trying;
        self.last_program = false;
        // (A table or list written to a file ends with the line PowerShell leaves after it)
        if let Out::File(file, Some(formatting)) = out
            && formatting.pending_blank
        {
            let _ = file.write_all(b"\n");
            formatting.pending_blank = false;
        }
        // (A translated script's throw, or stop at an error, ends it even where errors go nowhere, as PowerShell's does)
        // (In a translated script only the command written with 2>$null keeps its errors quiet: one inside it fails
        // its statement, which a try takes, or which ends only that statement)
        let thrown = |shell: &Self, message: &str| {
            crate::value::powershell_text() && (shell.terminating.as_deref() == Some(message) || shell.options.stop_on_error || errs == ErrTo::Null)
        };
        match result {
            Ok(()) => Ok(self.status == 0),
            Err(Flow::Fail(message)) => self.failed(&name, message, &redirects, out, 1),
            Err(Flow::Error(message)) if redirects.stderr == ErrTo::Null && matches!(command_kind(&name, self), Kind::Builtin) && !thrown(self, &message) => {
                let _ = message;
                self.status = 1;
                Ok(false)
            }
            Err(other) => Err(other),
        }
    }

    /// A command failed: say so where its errors go, and stop when told to.
    fn failed(&mut self, name: &str, message: String, redirects: &Redirects, out: &mut Out, code: i32) -> Res<bool> {
        self.status = code;
        let builtin = builtins::find(name).is_some();
        let text = if builtin && !message.starts_with(&format!("{name}:")) { format!("{name}: {message}") } else { message };
        // (`error`'s message is the script's own, as Write-Error's is)
        let text = if name == "error" { text.strip_prefix("error: ").map(str::to_string).unwrap_or(text) } else { text };
        // (A translated script's error is its message alone, as PowerShell's error record's is: caught, or taken in
        // with 2>&1)
        let record = match text.strip_prefix(&format!("{name}: ")) {
            Some(bare) if builtin && crate::value::powershell_text() => bare.to_string(),
            _ => text.clone(),
        };
        // (A failure that stops the script isn't redirected, as PowerShell's terminating errors aren't: 2026-12-11, a
        // `Set-Location -ErrorAction Stop` in a block run with `*>&1` was put out as a line and the script went on)
        let stops = self.options.stop_on_error && crate::value::powershell_text();
        match redirects.stderr {
            ErrTo::Null if !stops => return Ok(false),
            ErrTo::Out if !stops => {
                self.emit(out, Value::Str(record));
                return Ok(false);
            }
            _ => {}
        }
        if self.options.stop_on_error || (self.options.errexit && !crate::value::powershell_text()) {
            self.terminating = Some(record.clone());
            return Err(Flow::Error(record));
        }
        match &redirects.stderr_file {
            Some((path, append)) => {
                let mut file = open_output(path, *append)?;
                let _ = writeln!(file, "{text}");
            }
            None => self.write_err(&text),
        }
        Ok(false)
    }

    /// Runs programs piped one to the next, the first reading `input`, the last writing to `out`.
    fn run_programs(&mut self, commands: Vec<(&Command, Target2)>, input: Option<Vec<Value>>, out: &mut Out) -> Res<bool> {
        let mut spawns = Vec::new();
        let mut all_redirects = Vec::new();
        for (command, target) in &commands {
            let Target2::Program(program) = target else { unreachable!("only programs") };
            let (args, bare) = self.marked_args(&command.args)?;
            let texts = program_texts(args, Some(&bare));
            spawns.push(self.spawn(program.clone(), texts));
            all_redirects.push(self.redirects(command)?);
        }
        let count = spawns.len();
        let mut stdins = Vec::new();
        let mut stdouts = Vec::new();
        let mut stderrs = Vec::new();
        let mut first_in = Some(match (&all_redirects[0].stdin, input) {
            (Some(path), _) => Input::File(std::fs::File::open(path).map_err(|e| Flow::Fail(format!("{}: {e}", path.display())))?),
            (None, Some(values)) => Input::Bytes(values_text(&values).into_bytes()),
            (None, None) if self.stdin => Input::Inherit,
            (None, None) => Input::Null,
        });
        let mut capture_reader = None;
        let mut next_in: Option<Input> = None;
        for (i, redirects) in all_redirects.iter().enumerate() {
            let stdin = if i == 0 { first_in.take().expect("first input") } else { next_in.take().expect("piped input") };
            let (stdout, pipe_out) = if let Some((path, append)) = &redirects.stdout {
                (output_file(path, *append)?, None)
            } else if i + 1 < count {
                let (reader, writer) = std::io::pipe().map_err(|e| Flow::Fail(e.to_string()))?;
                next_in = Some(Input::Pipe(reader));
                (Output::Pipe(writer), None)
            } else {
                match out {
                    Out::Print => (self.stdout.output(), None),
                    Out::Discard => (Output::Null, None),
                    Out::File(file, _) => (Output::File(file.try_clone().map_err(|e| Flow::Fail(e.to_string()))?), None),
                    Out::Capture(_) | Out::Stream(_) => {
                        let (reader, writer) = std::io::pipe().map_err(|e| Flow::Fail(e.to_string()))?;
                        capture_reader = Some(reader);
                        let copy = writer.try_clone().map_err(|e| Flow::Fail(e.to_string()))?;
                        (Output::Pipe(writer), Some(copy))
                    }
                }
            };
            if i + 1 < count && redirects.stdout.is_some() {
                next_in = Some(Input::Null);
            }
            let stderr = match redirects.stderr {
                ErrTo::Null => Output::Null,
                ErrTo::Out => match (&stdout, pipe_out) {
                    (_, Some(copy)) => Output::Pipe(copy),
                    (Output::Pipe(p), None) => Output::Pipe(p.try_clone().map_err(|e| Flow::Fail(e.to_string()))?),
                    (Output::File(f), None) => Output::File(f.try_clone().map_err(|e| Flow::Fail(e.to_string()))?),
                    (Output::Null, None) => Output::Null,
                    (_, None) => self.stdout.output(),
                },
                ErrTo::Term => match &redirects.stderr_file {
                    Some((path, append)) => output_file(path, *append)?,
                    None => match &self.stderr {
                        Term::Process => Output::Inherit,
                        Term::Writer(w) => Output::Shared(w.clone()),
                    },
                },
            };
            stdins.push(stdin);
            stdouts.push(stdout);
            stderrs.push(stderr);
        }
        let system = self.system.clone();
        let mut codes = vec![0; count];
        let mut captured = Vec::new();
        let streaming = matches!(out, Out::Stream(_));
        std::thread::scope(|scope| {
            let streamed = if streaming { capture_reader.take() } else { None };
            let reader = capture_reader.take().map(|mut reader| {
                scope.spawn(move || {
                    let mut bytes = Vec::new();
                    let _ = reader.read_to_end(&mut bytes);
                    bytes
                })
            });
            let mut handles = Vec::new();
            for ((spawn, (stdin, stdout)), stderr) in spawns.iter().zip(stdins.into_iter().zip(stdouts)).zip(stderrs) {
                let system = system.clone();
                handles.push(scope.spawn(move || system.run(spawn, stdin, stdout, stderr)));
            }
            // (Streamed: each line sent on as the programs write it)
            if let Some(reader) = streamed {
                let mut lines = std::io::BufRead::split(std::io::BufReader::new(reader), b'\n');
                while let Some(Ok(line)) = lines.next() {
                    let line = String::from_utf8_lossy(&line);
                    self.emit(out, Value::Str(line.strip_suffix('\r').unwrap_or(&line).to_string()));
                }
            }
            for (i, handle) in handles.into_iter().enumerate() {
                codes[i] = match handle.join() {
                    Ok(Ok(code)) => code,
                    Ok(Err(error)) => {
                        self.write_err(&format!("{}: {error}", spawns[i].program));
                        if error.kind() == std::io::ErrorKind::NotFound { 127 } else { 126 }
                    }
                    Err(_) => 1,
                };
            }
            if let Some(reader) = reader {
                captured = reader.join().unwrap_or_default();
            }
        });
        if matches!(out, Out::Capture(_) | Out::Stream(_)) && !captured.is_empty() {
            let text = String::from_utf8_lossy(&captured).into_owned();
            for line in text.lines() {
                self.emit(out, Value::Str(line.strip_suffix('\r').unwrap_or(line).to_string()));
            }
        }
        let code = *codes.last().unwrap_or(&0);
        self.status = code;
        self.last_program = true;
        self.set_global("exitcode", Value::Int(code as i64));
        Ok(code == 0)
    }

    // Functions and scripts

    fn call_function(&mut self, def: &FnDef, args: Vec<Value>, bare: &[bool], input: Option<Vec<Value>>, out: &mut Out) -> Res<()> {
        if self.calls >= MOST_CALLS {
            return Err(Flow::Error(format!("{}: functions called each other more than {MOST_CALLS} deep", def.name)));
        }
        self.scopes.push(HashMap::new());
        self.calls += 1;
        let options = self.options;
        let result = (|| {
            let rest = self.bind(&def.params, args, Some(bare), &def.name)?;
            self.set_var("args", args_value(rest, false));
            self.set_var("input", Value::list(input.unwrap_or_default()));
            self.status = 0;
            self.unrolled(out, |shell, out| match shell.function_body(def, out) {
                Ok(()) => Ok(()),
                Err(Flow::Return(value)) => {
                    if !matches!(value, Value::Null) {
                        shell.emit(out, value);
                    }
                    Ok(())
                }
                Err(Flow::Break | Flow::Continue) => Err(Flow::Error("break or continue outside a loop".into())),
                Err(other) => Err(other),
            })
        })();
        self.calls -= 1;
        self.scopes.pop();
        // (A PowerShell function's preferences are its own too)
        if crate::value::powershell_text() {
            self.options = options;
        }
        result
    }

    /// A function's body run, or the Pester mock standing in for it while a test mocks it.
    fn function_body(&mut self, def: &FnDef, out: &mut Out) -> Res<()> {
        #[cfg(feature = "pester")]
        if let Some(result) = crate::pester::run_mock(self, def, out) {
            return result;
        }
        self.run_block(&def.body, out)
    }

    /// Binds arguments to parameters in the innermost scope: `--name value` (or `-Name value`, any case) by name,
    /// switches when named, the rest in order. Gives what no parameter took, in order, or binds it to the `...rest`
    /// parameter. `bare`: which arguments were written bare, when known.
    fn bind(&mut self, params: &Params, args: Vec<Value>, bare: Option<&[bool]>, what: &str) -> Res<Vec<(Value, bool)>> {
        let mut bound: Vec<Option<Value>> = vec![None; params.len()];
        let powershell = crate::value::powershell_text();
        // (What no name took, by its place: what may go to the parameters in order, and what may not, a `-name` no
        // parameter has, with its value, as PowerShell keeps them)
        let (mut positional, mut unknown) = (Vec::new(), Vec::new());
        let named = |text: &str| param_named(params, text, powershell);
        // (In a translated script, only a word written as a parameter names one: `'-n'` and a variable holding it are
        // values)
        let quoted = |at: usize, text: &str| powershell && !(text.starts_with("--") && text.contains(':')) && bare.is_some_and(|bare| !bare.get(at).copied().unwrap_or(false));
        let parameter = |at: usize, value: &Value| matches!(value, Value::Str(text) if text.strip_prefix('-').is_some_and(|name| name.starts_with(|c: char| c.is_alphabetic() || c == '_')) && !quoted(at, text));
        // (A parameter every function with [CmdletBinding()] has, named by an argument)
        let common_named = |arg: &Value| match arg {
            Value::Str(text) if powershell => common_parameter(text.trim_start_matches('-').split(':').next().unwrap_or_default()).map_err(Flow::Error),
            _ => Ok(None),
        };
        // (The parameters given, in the order $PSBoundParameters has them: those named, then those by place)
        let mut order: Vec<Result<usize, (&str, Value)>> = Vec::new();
        let mut args = args.into_iter().enumerate().peekable();
        while let Some((at, arg)) = args.next() {
            // (What a splat gives: a hashtable's value goes to the parameter its key names, a switch's too)
            let mut given_value = None;
            let arg = match crate::value::Given::of(&arg) {
                Some(crate::value::Given::Pair(name, value)) => {
                    let word = format!("-{name}");
                    if let Some(i) = named(&word).map_err(Flow::Error)? {
                        if bound[i].is_some() {
                            return Err(Flow::Error(specified_twice(&params[i].name)));
                        }
                        bound[i] = Some(if params[i].switch { Value::Bool(value.truthy()) } else { value });
                        order.push(Ok(i));
                        continue;
                    }
                    given_value = Some(value);
                    Value::Str(format!("{word}:"))
                }
                Some(crate::value::Given::Word(word, value)) => {
                    given_value = value;
                    Value::Str(word)
                }
                None => arg,
            };
            let was_given = given_value.is_some();
            let quoted = |at: usize, text: &str| !was_given && quoted(at, text);
            let parameter = |at: usize, value: &Value| was_given || parameter(at, value);
            let mut args_next = |args: &mut std::iter::Peekable<std::iter::Enumerate<std::vec::IntoIter<Value>>>| given_value.take().or_else(|| args.next().map(|(_, value)| value));
            let found = match &arg {
                Value::Str(text) if text.starts_with('-') && !text.starts_with("---") && !quoted(at, text) => named(text).map_err(Flow::Error)?,
                _ => None,
            };
            // (`-Name:` with its value the next argument, as a PowerShell function's $args hold `-Name:value`, passed on
            // with @args: 2026-12-14, the value went to no parameter, or the wrong one. A switch given so is on, and
            // leaves its value to the next parameter, as PowerShell does there)
            order.extend(found.map(Ok));
            if powershell && let Some(i) = found && bound[i].is_some() {
                return Err(Flow::Error(specified_twice(&params[i].name)));
            }
            let colon = powershell && matches!(&arg, Value::Str(text) if text.len() > 2 && text.ends_with(':')) && parameter(at, &arg);
            match found {
                Some(i) if colon && params[i].switch => {
                    bound[i] = Some(Value::Bool(true));
                    positional.extend(was_given.then(|| args_next(&mut args)).flatten().map(|value| (at, value)));
                }
                Some(i) if colon => bound[i] = Some(args_next(&mut args).unwrap_or_default()),
                Some(i) if params[i].switch => {
                    let text = arg.to_text();
                    bound[i] = Some(Value::Bool(match text.split_once(':') {
                        Some((_, value)) => !matches!(value.trim_start_matches('$').to_lowercase().as_str(), "false" | "0"),
                        None => true,
                    }));
                }
                // (-Name:value, as PowerShell's: the value is after the colon)
                Some(i) if arg.to_text().contains(':') => {
                    let text = arg.to_text();
                    bound[i] = Some(Value::Str(text.split_once(':').map(|(_, v)| v.to_string()).unwrap_or_default()));
                }
                Some(i) => match args.next() {
                    Some((_, value)) => bound[i] = Some(value),
                    None if powershell => return Err(Flow::Error(format!("Missing an argument for parameter '{}'. Specify a parameter of type 'System.Object' and try again.", crate::translate::written_name(&params[i].name)))),
                    None => return Err(Flow::Error(format!("{what}: --{} needs a value", params[i].name))),
                },
                // (One that takes no more than its parameters refuses a name it hasn't, as PowerShell does one with
                // [CmdletBinding()] or [Parameter()]: 2026-12-15, the script ran without what it was given)
                None if params.strict && parameter(at, &arg) && (common_named(&arg)?.is_some() || !params.iter().any(|p| p.rest)) => {
                    let text = arg.to_text();
                    let (name, value) = text.trim_start_matches('-').split_once(':').map_or((text.trim_start_matches('-'), None), |(n, v)| (n, Some(v.to_string())));
                    let Some(common) = common_named(&arg)? else {
                        return Err(Flow::Error(if powershell { format!("A parameter cannot be found that matches parameter name '{name}'.") } else { format!("{what}: no parameter takes '{text}'") }));
                    };
                    let value = match value.filter(|v| !v.is_empty()) {
                        Some(value) => Some(Value::Str(value)),
                        None if colon || common.1 => args_next(&mut args),
                        None => None,
                    };
                    let on = value.as_ref().is_none_or(|v| !matches!(v.to_text().trim_start_matches('$').to_lowercase().as_str(), "false" | "0"));
                    // ($PSBoundParameters has these too: a script reads ['Debug'] there, 2026-12-15)
                    order.push(Err((common.0, if common.1 { value.clone().unwrap_or_default() } else { Value::Bool(on) })));
                    match common.0.to_lowercase().as_str() {
                        // (What it would only describe or ask about isn't done instead)
                        "whatif" | "confirm" if on => {
                            return Err(Flow::Error(format!("A parameter cannot be found that matches parameter name '{name}'.")));
                        }
                        "erroraction" => self.options.stop_on_error = value.is_some_and(|v| v.to_text().eq_ignore_ascii_case("stop")),
                        _ => {}
                    }
                }
                None if powershell && bare.is_some() && parameter(at, &arg) => {
                    unknown.extend(left_apart(arg, true).into_iter().map(|(value, name)| (at, value, name)));
                    if let Some(value) = given_value.take() {
                        unknown.push((at, value, false));
                        continue;
                    }
                    unknown.extend(args.next_if(|(at, next)| colon || !(parameter(*at, next) || matches!(next, Value::Str(text) if text.starts_with("--") && !quoted(*at, text) && matches!(named(text), Ok(Some(_)))))).map(|(at, value)| (at, value, false)));
                }
                None => positional.push((at, arg)),
            }
        }
        let mut positional = positional.into_iter();
        let mut places: Vec<usize> = (0..params.len()).filter(|i| params[*i].place.is_some()).collect();
        places.sort_by_key(|i| params[*i].place);
        for i in places {
            if bound[i].is_none() {
                bound[i] = positional.next().map(|(_, value)| value);
                order.extend(bound[i].is_some().then_some(Ok(i)));
            }
        }
        unknown.extend(positional.map(|(at, value)| (at, value, false)));
        unknown.sort_by_key(|(at, ..)| *at);
        let mut left: Vec<(Value, bool)> = unknown.into_iter().map(|(_, value, name)| (value, name)).collect();
        if let Some(i) = params.iter().position(|p| p.rest) {
            match &bound[i] {
                None if left.is_empty() => {}
                // (One list given for it is the list)
                None if left.len() == 1 && matches!(left[0].0, Value::List(_)) => bound[i] = left.pop().map(|(value, _)| value),
                None => {
                    let mut items = crate::value::Items::from(std::mem::take(&mut left).into_iter().map(|(value, _)| value).collect::<Vec<_>>());
                    // (PowerShell's is a List, its items no longer marked as names)
                    items.kind = powershell.then(|| "System.Collections.Generic.List`1[System.Object]".into());
                    bound[i] = Some(Value::List(crate::value::shared(items)));
                }
                Some(_) => {}
            }
            order.extend(bound[i].is_some().then_some(Ok(i)));
        }
        if params.strict && let Some((extra, _)) = left.first() {
            let text = if matches!(extra, Value::Null) { "$null".to_string() } else { extra.to_text() };
            return Err(Flow::Error(if powershell { format!("A positional parameter cannot be found that accepts argument '{text}'.") } else { format!("{what}: no parameter takes '{text}'") }));
        }
        // ($psbound: the parameters given, by name, as PowerShell's $PSBoundParameters)
        let mut given = Map::table();
        for given_as in order {
            let i = match given_as {
                Ok(i) => i,
                Err((name, value)) => {
                    given.insert(name.to_string(), value);
                    continue;
                }
            };
            if let Some(value) = &bound[i] {
                let name = if powershell { crate::translate::written_name(&params[i].name) } else { &params[i].name };
                given.insert(name.to_string(), value.clone());
            }
        }
        for (i, param) in params.iter().enumerate() {
            let value = match bound[i].take() {
                Some(value) => value,
                None if param.switch && param.default.is_none() => Value::Bool(false),
                None => match &param.default {
                    Some(expr) => self.eval(expr)?,
                    None => Value::Null,
                },
            };
            self.set_var(&param.variable(), value);
        }
        self.set_var("psbound", Value::map(given));
        Ok(left)
    }

    fn call_script(&mut self, path: &Path, args: Vec<Value>, named: Vec<bool>, out: &mut Out) -> Res<()> {
        if self.calls >= MOST_CALLS {
            return Err(Flow::Error(format!("{}: scripts called each other more than {MOST_CALLS} deep", path.display())));
        }
        let Script { block, lines, powershell } = match self.ready(path, is_powershell(path)).map_err(Flow::Fail)? {
            Ready::Script(script) => script,
            Ready::Pwsh(pwsh) => return self.run_with_pwsh(pwsh, path, args, named, out),
        };
        let map = lines.clone();
        self.scopes.push(HashMap::new());
        let scope = self.scopes.len() - 1;
        self.frames.push(Frame { path: Some(path.to_path_buf()), lines, args, named, started: false, scope });
        self.calls += 1;
        let line = self.line;
        self.status = 0;
        let was = crate::value::set_powershell_text(powershell);
        // (A PowerShell script's $ErrorActionPreference and the like are its own, as PowerShell keeps them)
        let options = self.options;
        // (A script's `return $x` puts out $x, as a function's does)
        let result = self.unrolled(out, |shell, out| match shell.run_block(&block, out) {
            Err(Flow::Return(value)) => {
                if !matches!(value, Value::Null) {
                    shell.emit(out, value);
                }
                Ok(())
            }
            other => other,
        });
        if powershell {
            self.options = options;
            // (A PowerShell script run from Proxy Terminal's own ends its formatting as it ends)
            if !was {
                self.end_formatting();
            }
        }
        crate::value::set_powershell_text(was);
        self.calls -= 1;
        self.scopes.pop();
        self.frames.pop();
        let result = match result {
            Ok(()) | Err(Flow::Return(_)) => Ok(()),
            Err(Flow::Exit(code)) => {
                self.status = code;
                self.set_global("exitcode", Value::Int(code as i64));
                Ok(())
            }
            Err(Flow::Error(message)) => Err(Flow::Error(format!("{message} ({}, line {})", path.display(), source_line(map.as_deref().map(Vec::as_slice), self.line)))),
            Err(other) => Err(other),
        };
        self.line = line;
        result
    }

    /// A script to run, translated when it's PowerShell. One that can't all be translated (or that dot-sources one that
    /// can't) is PowerShell's to run, when it's installed, so it does what it does there; what can't be is said first.
    /// Without PowerShell that's said too, and the script runs translated, failing where it reaches what isn't
    /// (2026-12-15: it ran so with PowerShell there, stopping part way).
    fn ready(&mut self, path: &Path, powershell: bool) -> Result<Ready, String> {
        let Some(text) = powershell.then(|| read_script(path).ok()).flatten() else {
            return load_script_as(path, powershell).map(Ready::Script);
        };
        let problems = match crate::translate::powershell(&text) {
            Ok(translated) => {
                let problems = self.sourced_problems(&translated.sourced, path);
                if problems.is_empty() {
                    return parsed(path, translated.text, Some(translated.lines), true).map(Ready::Script);
                }
                problems
            }
            Err(refused) => problem_lines(&refused, None),
        };
        match self.said_untranslated(&crate::value::path_text(path), &problems) {
            Some(pwsh) => Ok(Ready::Pwsh(pwsh)),
            None => load_script_as(path, powershell).map(Ready::Script),
        }
    }

    /// What can't be translated in the scripts a script dot-sources, and those they do: they run as part of it, so it
    /// can't be translated either.
    fn sourced_problems(&mut self, sourced: &[String], by: &Path) -> Vec<String> {
        let mut seen = HashSet::from([by.to_path_buf()]);
        let problems = self.problems_in(sourced, by, &mut seen);
        if !problems.is_empty() {
            // (Said with this one's, not again as each is run)
            self.said.extend(seen.iter().filter(|path| *path != by).map(|path| crate::value::path_text(path)));
        }
        problems
    }

    fn problems_in(&self, sourced: &[String], by: &Path, seen: &mut HashSet<PathBuf>) -> Vec<String> {
        let dir = by.parent().map(crate::value::path_text).unwrap_or_default();
        let mut problems = Vec::new();
        for name in sourced {
            let path = normalize(&self.cwd.join(name.replace("$PSScriptRoot", &dir)));
            if !is_powershell(&path) || !seen.insert(path.clone()) {
                continue;
            }
            let Ok(text) = read_script(&path) else { continue };
            match crate::translate::powershell(&text) {
                Ok(translated) => problems.extend(self.problems_in(&translated.sourced, &path, seen)),
                Err(refused) => problems.extend(problem_lines(&refused, Some(&path))),
            }
        }
        problems
    }

    /// Says what in a PowerShell script (or command) can't be translated, and that PowerShell runs it instead, giving
    /// its program, or that it isn't installed. Said once for a script this runs more than once.
    pub(crate) fn said_untranslated(&mut self, what: &str, problems: &[String]) -> Option<String> {
        const MOST: usize = 20;
        let pwsh = self.pwsh();
        if self.said.insert(what.to_string()) {
            let mut lines = vec![format!("proxsh: {what} can't be fully converted from PowerShell:")];
            lines.extend(problems.iter().take(MOST).map(|problem| format!("  {problem}")));
            if problems.len() > MOST {
                lines.push(format!("  and {} more", problems.len() - MOST));
            }
            lines.push(match &pwsh {
                Some(_) => "proxsh: running it with pwsh instead.".into(),
                None => "proxsh: pwsh isn't available to run it instead, so it runs only as far as it can be converted.".into(),
            });
            self.write_err(&lines.join("\n"));
        }
        pwsh
    }

    /// PowerShell's program, when it's installed (one that is this program by another name isn't it).
    pub(crate) fn pwsh(&self) -> Option<String> {
        let path_text = self.env_var("PATH").unwrap_or_default().to_string();
        let found = self.system.find("pwsh", &path_text, &self.cwd)?;
        let real = |path: &Path| std::fs::canonicalize(path).ok();
        let own = std::env::current_exe().ok().and_then(|own| real(&own));
        (own.is_none() || real(Path::new(&found)) != own).then_some(found)
    }

    /// A script run as a process of its own (`run-own`) ended with `message`: said where errors go now, as that process
    /// would write it, with exit code 1, as `pwsh -File` gives for a script a terminating error ends.
    pub(crate) fn ended_apart(&mut self, message: String, out: &mut Out) {
        match self.errs {
            ErrTo::Null => {}
            ErrTo::Out => self.emit(out, Value::Str(message)),
            ErrTo::Term => self.write_err(&message),
        }
        self.status = 1;
        self.set_global("exitcode", Value::Int(1));
    }

    /// Runs a script with PowerShell, its output and exit code as a called script's: the code is $LASTEXITCODE, and
    /// doesn't stop a script for `set -e`, as a script's doesn't in PowerShell.
    fn run_with_pwsh(&mut self, pwsh: String, path: &Path, args: Vec<Value>, bare: Vec<bool>, out: &mut Out) -> Res<()> {
        let (args, bare) = (args.into_iter(), bare.into_iter().chain(std::iter::repeat(false)));
        let words: Vec<(Value, bool)> = args.zip(bare).flat_map(|(value, bare)| match crate::value::Given::of(&value) {
            // (A switch turned off is given so: left out, the script's own default would be used)
            Some(crate::value::Given::Pair(name, Value::Bool(on))) => vec![(Value::Str(format!("-{name}:${on}")), true)],
            Some(given) => given.words(),
            None => vec![(value, bare)],
        }).collect();
        let path = crate::value::path_text(path);
        let mut texts = pwsh_switches();
        if words.iter().any(|(value, _)| !matches!(value, Value::Str(_) | Value::Int(_) | Value::Float(_))) {
            // (-File gives a script only text: a list, a map or $null is written in a command that runs the script)
            let args: String = words.iter().map(|(value, bare)| format!(" {}", if *bare { value.to_text() } else { powershell_literal(value, 0) })).collect();
            texts.extend(["-Command".to_string(), format!("& {}{args}; exit $LASTEXITCODE", powershell_literal(&Value::Str(path), 0))]);
        } else {
            texts.extend(["-File".to_string(), path]);
            texts.extend(words.into_iter().map(|(value, _)| value.to_text()));
        }
        let code = self.pwsh_code(pwsh, texts, out)?;
        self.status = code;
        self.last_program = false;
        self.set_global("exitcode", Value::Int(code as i64));
        Ok(())
    }

    /// Runs PowerShell with these arguments, giving its exit code.
    fn pwsh_code(&mut self, pwsh: String, texts: Vec<String>, out: &mut Out) -> Res<i32> {
        let spawn = self.spawn(pwsh, texts);
        let stdin = if self.stdin { Input::Inherit } else { Input::Null };
        self.run_one(&spawn, stdin, out)
    }

    /// Runs PowerShell in place of this program (a script or command it was started for can't all be translated), giving
    /// its exit code.
    fn pwsh_instead(&mut self, pwsh: String, rest: Vec<String>) -> i32 {
        let mut texts = pwsh_switches();
        texts.extend(rest);
        match self.pwsh_code(pwsh, texts, &mut Out::Print) {
            Ok(code) => code,
            Err(flow) => self.finish(flow),
        }
    }

    /// Runs a PowerShell command given as text (`-Command`), giving its exit code.
    pub fn run_powershell(&mut self, text: &str, args: Vec<String>) -> i32 {
        let cwd = self.cwd.join("command");
        let (translated, problems) = match crate::translate::powershell(text) {
            Ok(translated) => {
                let problems = self.sourced_problems(&translated.sourced, &cwd);
                (Some(translated), problems)
            }
            Err(refused) => (None, problem_lines(&refused, None)),
        };
        let translated = match translated.filter(|_| problems.is_empty()) {
            Some(translated) => translated,
            None => match self.said_untranslated("the command", &problems) {
                Some(pwsh) => {
                    let mut rest = vec!["-Command".to_string(), text.to_string()];
                    rest.extend(args);
                    return self.pwsh_instead(pwsh, rest);
                }
                None => match crate::translate::powershell_to_run(text) {
                    Ok(translated) => translated,
                    Err(_) => return 1,
                },
            },
        };
        self.set_args(args);
        crate::value::set_powershell_text(true);
        let code = self.run_source(&translated.text);
        self.end_formatting();
        code
    }

    /// Runs a block value with `$it` set, as `where` and `each` do, giving its output.
    pub fn run_with_it(&mut self, block: &Block, it: Value) -> Res<Vec<Value>> {
        let mut out = Out::Capture(Vec::new());
        // (The block is run for its value: its last command's status isn't the status of the command running it)
        let status = self.status;
        let result = self.with_it(it, |shell| shell.run_block(block, &mut out));
        self.status = status;
        match result {
            Ok(()) => {}
            Err(Flow::Return(value)) => {
                if let Out::Capture(values) = &mut out
                    && !matches!(value, Value::Null)
                {
                    values.push(value);
                }
            }
            Err(other) => return Err(other),
        }
        let Out::Capture(values) = out else { unreachable!("captured") };
        Ok(values)
    }

    /// Runs a block value, its output going to `out`, as `each` does as the pipeline's last command.
    /// Runs with `$it` set, as it was after. A block runs in the scope it's in (its variables stay, as PowerShell's
    /// ForEach-Object and Where-Object blocks' do), only `$it` its own.
    fn with_it<T>(&mut self, it: Value, run: impl FnOnce(&mut Self) -> T) -> T {
        let last = self.scopes.len() - 1;
        let before = self.scopes[last].insert("it".to_string(), it);
        let result = run(self);
        let last = self.scopes.len() - 1;
        match before {
            Some(value) => self.scopes[last].insert("it".to_string(), value),
            None => self.scopes[last].remove("it"),
        };
        result
    }

    pub fn run_block_with_it(&mut self, block: &Block, it: Value, out: &mut Out) -> Res<()> {
        self.unrolled(out, |shell, out| match shell.with_it(it, |shell| shell.run_block(block, out)) {
            Err(Flow::Return(value)) => {
                if !matches!(value, Value::Null) {
                    shell.emit(out, value);
                }
                Ok(())
            }
            other => other,
        })
    }

    /// Runs PowerShell code whose output is a command's: a list it puts out goes on as its items, as PowerShell's
    /// output does, so `@(F)` of a function returning a list of paths holds the paths, not one list (2026-12-10: a
    /// Publish read every changed file as one and incremented the wrong crate's version). `return ,$x` (`[$x]`)
    /// keeps a list whole. Proxy Terminal's own code puts out a list as one value.
    fn unrolled(&mut self, out: &mut Out, run: impl FnOnce(&mut Self, &mut Out) -> Res<()>) -> Res<()> {
        if !crate::value::powershell_text() || !matches!(out, Out::Capture(_)) {
            return run(self, out);
        }
        let mut inner = Out::Capture(Vec::new());
        let result = run(self, &mut inner);
        let Out::Capture(values) = inner else { unreachable!("captured") };
        for value in values {
            match value {
                Value::List(items) => owned(items).into_iter().for_each(|item| self.emit(out, item)),
                other => self.emit(out, other),
            }
        }
        result
    }

    /// `. name args` in a translated script: what PowerShell finds by that name, run in this scope, so the variables
    /// and functions it sets stay. `path` is the name as a file's, for one PowerShell knows as no command.
    pub fn dot_source(&mut self, name: &str, path: &Path, args: Vec<Value>, bare: Vec<bool>, input: Option<Vec<Value>>, out: &mut Out) -> Res<()> {
        let command = Command {
            name: Word { parts: vec![WordPart::Text { text: name.to_string(), bare: false }] },
            args: Vec::new(),
            redirects: Vec::new(),
            program: false,
        };
        match self.resolve(&command)? {
            Target2::Script(script) => self.source_named(&script, args, bare, out),
            Target2::Function(def) => self.dot_function(&def, args, &bare, input, out),
            Target2::Missing(_) if path.is_file() => self.source_named(path, args, bare, out),
            Target2::Missing(name) => {
                self.status = 127;
                Err(if self.trying > 0 { Flow::Error(not_recognized(&name)) } else { Flow::Fail(format!("{name}: command not found")) })
            }
            Target2::Builtin(..) | Target2::Program(_) => self.run_named(name, args, bare, input, out),
        }
    }

    /// Runs a function in its caller's scope (`. name`): its parameters and variables stay there, but `$args` and the
    /// like are the caller's own again.
    fn dot_function(&mut self, def: &FnDef, args: Vec<Value>, bare: &[bool], input: Option<Vec<Value>>, out: &mut Out) -> Res<()> {
        if self.calls >= MOST_CALLS {
            return Err(Flow::Error(format!("{}: functions called each other more than {MOST_CALLS} deep", def.name)));
        }
        let own = ["args", "input", "psbound"].map(|name| (name, self.get_var(name)));
        self.calls += 1;
        let result = (|| {
            let rest = self.bind(&def.params, args, Some(bare), &def.name)?;
            self.set_var("args", args_value(rest, false));
            self.set_var("input", Value::list(input.unwrap_or_default()));
            self.status = 0;
            self.unrolled(out, |shell, out| match shell.function_body(def, out) {
                Err(Flow::Return(value)) => {
                    if !matches!(value, Value::Null) {
                        shell.emit(out, value);
                    }
                    Ok(())
                }
                other => other,
            })
        })();
        self.calls -= 1;
        for (name, value) in own {
            self.set_var(name, value);
        }
        result
    }

    /// Runs a command named by a value with arguments, as `run` does.
    pub fn run_named(&mut self, name: &str, args: Vec<Value>, bare: Vec<bool>, input: Option<Vec<Value>>, out: &mut Out) -> Res<()> {
        let command = Command {
            name: Word { parts: vec![WordPart::Text { text: name.to_string(), bare: false }] },
            args: Vec::new(),
            redirects: Vec::new(),
            program: false,
        };
        let target = self.resolve(&command)?;
        match target {
            Target2::Builtin(name, run) => {
                self.status = 0;
                let (args, bare) = if matches!(name.as_str(), "run" | "run-own" | "source") { (args, bare) } else { plain_words(args, bare) };
                builtins::invoke(self, run, builtins::Call { name, args, bare, input }, out)
            }
            Target2::Function(def) => self.call_function(&def, args, &bare, input, out),
            Target2::Script(path) => self.call_script(&path, args, bare, out),
            Target2::Missing(name) => {
                self.status = 127;
                fail(format!("{name}: command not found"))
            }
            Target2::Program(program) => {
                let texts = program_texts(args, Some(&bare));
                let spawn = self.spawn(program, texts);
                let stdin = match input {
                    Some(values) => Input::Bytes(values_text(&values).into_bytes()),
                    None if self.stdin => Input::Inherit,
                    None => Input::Null,
                };
                let code = self.run_one(&spawn, stdin, out)?;
                self.status = code;
                self.set_global("exitcode", Value::Int(code as i64));
                Ok(())
            }
        }
    }

    fn run_one(&mut self, spawn: &Spawn, stdin: Input, out: &mut Out) -> Res<i32> {
        let stderr = match &self.stderr {
            Term::Process => Output::Inherit,
            Term::Writer(w) => Output::Shared(w.clone()),
        };
        let system = self.system.clone();
        let result = match out {
            Out::Capture(values) => {
                let (mut reader, writer) = std::io::pipe().map_err(|e| Flow::Fail(e.to_string()))?;
                let (code, bytes) = std::thread::scope(|scope| {
                    let reading = scope.spawn(move || {
                        let mut bytes = Vec::new();
                        let _ = reader.read_to_end(&mut bytes);
                        bytes
                    });
                    let code = system.run(spawn, stdin, Output::Pipe(writer), stderr);
                    (code, reading.join().unwrap_or_default())
                });
                for line in String::from_utf8_lossy(&bytes).lines() {
                    values.push(Value::Str(line.strip_suffix('\r').unwrap_or(line).to_string()));
                }
                code
            }
            Out::Stream(_) => {
                // (Each line sent on as the program writes it)
                let (reader, writer) = std::io::pipe().map_err(|e| Flow::Fail(e.to_string()))?;
                std::thread::scope(|scope| {
                    let running = scope.spawn(move || system.run(spawn, stdin, Output::Pipe(writer), stderr));
                    let mut lines = std::io::BufRead::split(std::io::BufReader::new(reader), b'\n');
                    while let Some(Ok(line)) = lines.next() {
                        let line = String::from_utf8_lossy(&line);
                        self.emit(out, Value::Str(line.strip_suffix('\r').unwrap_or(&line).to_string()));
                    }
                    running.join().unwrap_or_else(|_| Err(std::io::Error::other("the program's thread stopped")))
                })
            }
            Out::Print => system.run(spawn, stdin, self.stdout.output(), stderr),
            Out::Discard => system.run(spawn, stdin, Output::Null, stderr),
            Out::File(file, _) => {
                let file = file.try_clone().map_err(|e| Flow::Fail(e.to_string()))?;
                system.run(spawn, stdin, Output::File(file), stderr)
            }
        };
        result.map_err(|e| Flow::Fail(format!("{}: {e}", spawn.program)))
    }

    // Words and expressions

    /// A command's arguments as values: a word that is only a variable or `(...)` keeps its value; other words are
    /// text, and a bare pattern becomes the files it matches. With them, which were written bare (a leading `-` making them a flag).
    pub fn marked_args(&mut self, words: &[Word]) -> Res<(Vec<Value>, Vec<bool>)> {
        let mut values = Vec::new();
        let mut bare = Vec::new();
        for word in words {
            if let [WordPart::Var(var)] = word.parts.as_slice() {
                values.push(self.var_value(var)?);
                bare.push(false);
                continue;
            }
            if let [WordPart::Expr(expr)] = word.parts.as_slice() {
                let value = self.eval(expr)?;
                // (A splat's words are arguments of their own, its -names flags, as PowerShell's @name gives them; what
                // is given by how it's taken stays whole: `Given`)
                let words = match &value {
                    Value::Map(map) if map.borrow().1 == crate::value::MapKind::Splat => match map.borrow().get("Splat") {
                        Some(Value::List(words)) => Some(words.borrow().to_vec()),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(words) = words {
                    for word in words.iter() {
                        let (word, name) = match crate::value::Given::of(word) {
                            Some(crate::value::Given::Word(word, None)) => (Value::Str(word), true),
                            // (In Proxy Terminal's own language, a word starting with a dash is one)
                            _ => (word.clone(), !crate::value::powershell_text() && matches!(word, Value::Str(text) if text.starts_with('-'))),
                        };
                        bare.push(name);
                        values.push(word);
                    }
                    continue;
                }
                values.push(value);
                bare.push(false);
                continue;
            }
            let pattern = word.parts.iter().any(|p| matches!(p, WordPart::Text { text, bare: true } if crate::glob::is_pattern(text)));
            let (text, files) = self.word_text_and_pattern(word)?;
            if pattern {
                let found = crate::glob::expand(&files, &self.cwd);
                if !found.is_empty() {
                    bare.extend(std::iter::repeat_n(false, found.len()));
                    values.extend(found.into_iter().map(Value::Str));
                    continue;
                }
            }
            bare.push(matches!(word.parts.first(), Some(WordPart::Text { bare: true, .. })));
            values.push(Value::Str(text));
        }
        Ok((values, bare))
    }

    fn tilde(&self, text: &str) -> String {
        match (text.strip_prefix('~'), self.home()) {
            (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
                format!("{}{}", crate::value::path_text(&home), rest)
            }
            _ => text.to_string(),
        }
    }

    pub fn word_text(&mut self, word: &Word) -> Res<String> {
        Ok(self.word_text_and_pattern(word)?.0)
    }

    /// A word's text, and the pattern it names files by: its bare text as written (where `*`, `?` and `[` match
    /// names), every other part (quoted text, a variable's or a command's value, the home folder `~` stands for)
    /// matching only itself, so data never becomes a wildcard.
    fn word_text_and_pattern(&mut self, word: &Word) -> Res<(String, String)> {
        let mut text = String::new();
        let mut pattern = String::new();
        for (i, part) in word.parts.iter().enumerate() {
            let value = match part {
                WordPart::Text { text: t, bare: true } => {
                    let expanded = if i == 0 && t.starts_with('~') { self.tilde(t) } else { t.clone() };
                    // (Only the home folder put in for `~` is data; the rest is the pattern as written)
                    let written = t.len() - usize::from(expanded != *t);
                    pattern.push_str(&crate::glob::escape(&expanded[..expanded.len() - written]));
                    pattern.push_str(&expanded[expanded.len() - written..]);
                    text.push_str(&expanded);
                    continue;
                }
                WordPart::Text { text: t, bare: false } => t.clone(),
                WordPart::Quoted(parts) => self.interpolate(parts)?,
                WordPart::Var(var) => self.var_value(var)?.to_text(),
                WordPart::Expr(expr) => self.eval(expr)?.to_text(),
            };
            pattern.push_str(&crate::glob::escape(&value));
            text.push_str(&value);
        }
        Ok((text, pattern))
    }

    fn interpolate(&mut self, parts: &[StrPart]) -> Res<String> {
        let mut text = String::new();
        for part in parts {
            match part {
                StrPart::Text(t) => text.push_str(t),
                StrPart::Var(var) => text.push_str(&self.var_value(var)?.to_text()),
                StrPart::Sub(block) => {
                    let mut out = Out::Capture(Vec::new());
                    self.for_value(|shell| shell.run_block(block, &mut out))?;
                    let Out::Capture(values) = out else { unreachable!("captured") };
                    text.push_str(&collapse(values).to_text());
                }
            }
        }
        Ok(text)
    }

    fn var_value(&mut self, var: &VarRef) -> Res<Value> {
        // (A part of a variable is read where it is, not from a copy of all of it: a long list's item, a big map's key)
        if let Some(first) = var.path.first() {
            let key = match first {
                Accessor::Field(_) => None,
                Accessor::Index(expr) => Some(self.eval(expr)?),
            };
            // (Names the shell gives meanings of its own are read as get_var reads them)
            let special = matches!(var.name.as_str(), "?" | "env" | "os" | "pid" | "arch" | "scriptpath" | "scriptdir" | "HOME") || var.name.parse::<usize>().is_ok();
            if let Some(held) = self.scopes.iter().rev().find_map(|scope| scope.get(&var.name)).filter(|_| !special) {
                let part = match (first, &key) {
                    (Accessor::Field(name), _) => match held.field(name) {
                        Some(v) => v,
                        None => match held {
                            Value::Null | Value::Map(_) => Value::Null,
                            // (PowerShell gives $null for a member a value hasn't)
                            _ if crate::value::powershell_text() => Value::Null,
                            other => return Err(Flow::Error(format!("${}: a {} has no field '{name}'", var.name, other.type_name()))),
                        },
                    },
                    (Accessor::Index(_), Some(at)) => held.index(at).unwrap_or(Value::Null),
                    (Accessor::Index(_), None) => Value::Null,
                };
                return self.access(part, &var.path[1..], &var.name);
            }
            let value = self.get_var(&var.name);
            let part = match (first, key) {
                (Accessor::Index(_), Some(at)) => value.index(&at).unwrap_or(Value::Null),
                _ => return self.access(value, &var.path, &var.name),
            };
            return self.access(part, &var.path[1..], &var.name);
        }
        Ok(self.get_var(&var.name))
    }

    fn access(&mut self, mut value: Value, path: &[Accessor], what: &str) -> Res<Value> {
        for accessor in path {
            value = match accessor {
                Accessor::Field(name) => match value.field(name) {
                    Some(v) => v,
                    None => match &value {
                        Value::Null => Value::Null,
                        Value::Map(_) => Value::Null,
                        _ if crate::value::powershell_text() => Value::Null,
                        other => {
                            return Err(Flow::Error(format!("${what}: a {} has no field '{name}'", other.type_name())));
                        }
                    },
                },
                Accessor::Index(expr) => {
                    let at = self.eval(expr)?;
                    value.index(&at).unwrap_or(Value::Null)
                }
            };
        }
        Ok(value)
    }

    pub fn eval(&mut self, expr: &Expr) -> Res<Value> {
        Ok(match expr {
            Expr::Lit(value) => value.clone(),
            Expr::Str(parts) => Value::Str(self.interpolate(parts)?),
            Expr::Var(var) => self.var_value(var)?,
            Expr::Sub(block) => {
                let mut out = Out::Capture(Vec::new());
                self.for_value(|shell| shell.run_block(block, &mut out))?;
                let Out::Capture(values) = out else { unreachable!("captured") };
                collapse(values)
            }
            Expr::List(items) => {
                let mut values = Vec::new();
                for item in items {
                    values.push(self.eval(item)?);
                }
                Value::list(values)
            }
            Expr::Map(entries) => {
                let mut map = Map::table();
                for (key, value) in entries {
                    let value = self.eval(value)?;
                    map.insert(key.clone(), value);
                }
                Value::map(map)
            }
            Expr::Block(block) => Value::Block(block.clone()),
            Expr::Access(inner, path) => {
                let value = self.eval(inner)?;
                self.access(value, path, "(...)")?
            }
            Expr::Not(inner) => Value::Bool(!self.eval(inner)?.truthy()),
            Expr::Neg(inner) => {
                let value = self.eval(inner)?;
                match value.as_number() {
                    Some(crate::value::Number::Int(n)) => n.checked_neg().map_or(Value::Float(-(n as f64)), Value::Int),
                    Some(crate::value::Number::Float(f)) => Value::Float(-f),
                    None => return Err(Flow::Error(format!("can't make '{}' negative", value.to_text()))),
                }
            }
            Expr::Binary(left, op, right) => {
                let left = self.eval(left)?;
                let right = self.eval(right)?;
                self.binary(left, *op, right)?
            }
        })
    }

    pub(crate) fn binary(&mut self, left: Value, op: BinOp, right: Value) -> Res<Value> {
        use crate::value::Number;
        // (In a translated script a comparison with a list on its left is PowerShell's filter: the items for which it
        // holds, as `$a -eq 1` gives every 1 in $a and `$a -ne $null` the items that aren't null)
        if crate::value::powershell_text()
            && let Value::List(items) = &left
            && matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Match | BinOp::NotMatch | BinOp::EqI | BinOp::NeI | BinOp::LtI | BinOp::GtI | BinOp::LeI | BinOp::GeI)
        {
            // (A list holding itself is filtered once: met again, it isn't kept)
            let Some(_walking) = crate::value::walk_into("filter", &left) else { return Ok(Value::list(Vec::new())) };
            let items = items.borrow().clone();
            let mut kept = Vec::new();
            for item in items {
                if self.binary(item.clone(), op, right.clone())?.truthy() {
                    kept.push(item);
                }
            }
            return Ok(Value::list(kept));
        }
        // (The operators ignoring case are their symbols' on text in small letters)
        let exact = match op {
            BinOp::EqI => Some(BinOp::Eq),
            BinOp::NeI => Some(BinOp::Ne),
            BinOp::LtI => Some(BinOp::Lt),
            BinOp::GtI => Some(BinOp::Gt),
            BinOp::LeI => Some(BinOp::Le),
            BinOp::GeI => Some(BinOp::Ge),
            BinOp::InI => Some(BinOp::In),
            BinOp::NotInI => Some(BinOp::NotIn),
            _ => None,
        };
        // (A key is looked for in the map itself: folding the map would copy every key and value for each look, 2026-12-11:
        // a .proxsh counting with a map ran a third slower than its .ps1, whose maps aren't copied)
        if let (BinOp::InI | BinOp::NotInI, Value::Map(map)) = (op, &right) {
            let key = fold_case(left).to_text();
            let map = map.borrow();
            let found = if crate::value::powershell_text() {
                map.get_loose(&key).is_some()
            } else {
                map.get(&key).is_some() || map.0.iter().any(|(k, _)| k.to_lowercase() == key)
            };
            return Ok(Value::Bool(found == (op == BinOp::InI)));
        }
        if let Some(exact) = exact {
            return self.binary(fold_case(left), exact, fold_case(right));
        }
        // (Dates and lengths of time: a date and a length make a date, two dates a length)
        match (&left, &right, op) {
            (Value::Date(d), Value::Span(secs), BinOp::Add | BinOp::Sub) | (Value::Span(secs), Value::Date(d), BinOp::Add) => {
                let by = (secs * 1000.0).round();
                let by = if op == BinOp::Sub { -by } else { by };
                // (Past the years 1 to 9999 a date can't go, as .NET's DateTime can't)
                let moved = (by.abs() < 1e18).then(|| d.checked_add_ms(by as i64)).flatten();
                return match moved {
                    Some(ms) => Ok(Value::Date(self.date_at(ms))),
                    None => Err(Flow::Error(format!("{} moved by {} is outside the years 1 to 9999", left.to_text(), crate::clock::span_text(by / 1000.0)))),
                };
            }
            (Value::Date(a), Value::Date(b), BinOp::Sub) => return Ok(Value::Span((a.ms - b.ms) as f64 / 1000.0)),
            (Value::Span(a), Value::Span(b), BinOp::Add) => return Ok(Value::Span(a + b)),
            (Value::Span(a), Value::Span(b), BinOp::Sub) => return Ok(Value::Span(a - b)),
            (Value::Span(a), n, BinOp::Mul | BinOp::Div) if n.as_number().is_some() => {
                let n = n.as_number().map(|n| n.as_f64()).unwrap_or(1.0);
                return Ok(Value::Span(if op == BinOp::Mul { a * n } else { a / n }));
            }
            _ => {}
        }
        Ok(match op {
            BinOp::Eq => Value::Bool(crate::value::equals_as_operator(&left, &right)),
            BinOp::Ne => Value::Bool(!crate::value::equals_as_operator(&left, &right)),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let Some(order) = compare(&left, &right) else {
                    return Err(Flow::Error(format!(
                        "can't compare a {} with a {}",
                        left.type_name(),
                        right.type_name()
                    )));
                };
                Value::Bool(match op {
                    BinOp::Lt => order.is_lt(),
                    BinOp::Le => order.is_le(),
                    BinOp::Gt => order.is_gt(),
                    _ => order.is_ge(),
                })
            }
            BinOp::Match | BinOp::NotMatch => {
                let pattern = right.to_text();
                let regex = crate::builtins::regex(&pattern).map_err(Flow::Error)?;
                let text = left.to_text();
                let found = regex.captures(&text).map_err(|e| Flow::Error(e.to_string()))?;
                let matched = found.is_some();
                if let Some(captures) = found {
                    let mut map = Map::new();
                    for (i, group) in captures.iter().enumerate() {
                        if let Some(group) = group {
                            map.insert(i.to_string(), Value::Str(group.as_str().to_string()));
                        }
                    }
                    for name in regex.capture_names().flatten() {
                        if let Some(group) = captures.name(name) {
                            map.insert(name.to_string(), Value::Str(group.as_str().to_string()));
                        }
                    }
                    self.set_var("matches", Value::map(map));
                }
                Value::Bool(matched == (op == BinOp::Match))
            }
            BinOp::In | BinOp::NotIn => {
                let found = match &right {
                    Value::List(items) => items.borrow().iter().any(|item| crate::value::equals_as_operator(item, &left)),
                    // (A translated script's keys are found ignoring case, as a hashtable's ContainsKey finds them)
                    Value::Map(map) if crate::value::powershell_text() => map.borrow().get_loose(&left.to_text()).is_some(),
                    Value::Map(map) => map.borrow().get(&left.to_text()).is_some(),
                    Value::Str(text) => text.contains(&left.to_text()),
                    other => crate::value::equals_as_operator(other, &left),
                };
                Value::Bool(found == (op == BinOp::In))
            }
            BinOp::Range => {
                let (Some(from), Some(to)) = (left.as_int(), right.as_int()) else {
                    return Err(Flow::Error("a range needs whole numbers".into()));
                };
                if from.abs_diff(to) >= MOST_RANGE as u64 {
                    return Err(Flow::Error(format!("a range can have at most {MOST_RANGE} numbers")));
                }
                Value::list(if from <= to {
                    (from..=to).map(Value::Int).collect()
                } else {
                    (to..=from).rev().map(Value::Int).collect()
                })
            }
            BinOp::Add => match (left, right) {
                (Value::Str(a), b) => Value::Str(a + &b.to_text()),
                // (A new list or map, holding the items of both, as PowerShell's + makes)
                (Value::List(a), Value::List(b)) => {
                    let mut a = owned(a).values;
                    a.extend(b.borrow().iter().cloned());
                    Value::list(a)
                }
                (Value::List(a), b) => {
                    let mut a = owned(a).values;
                    a.push(b);
                    Value::list(a)
                }
                (Value::Map(a), Value::Map(b)) => {
                    let mut a = owned(a);
                    for (k, v) in b.borrow().0.iter() {
                        a.insert(k.clone(), v.clone());
                    }
                    Value::map(a)
                }
                (Value::Null, b) => b,
                (a, b) => arithmetic(&a, &b, op)?,
            },
            BinOp::Mul => match (&left, &right) {
                (Value::Str(a), b) => {
                    let times = usize::try_from(b.as_int().unwrap_or(0).max(0)).unwrap_or(usize::MAX);
                    match a.len().checked_mul(times).filter(|len| *len <= MOST_TEXT) {
                        Some(_) => Value::Str(a.repeat(times)),
                        None => return Err(Flow::Error(format!("text repeated {times} times would be longer than {MOST_TEXT} bytes"))),
                    }
                }
                _ => arithmetic(&left, &right, op)?,
            },
            BinOp::EqI | BinOp::NeI | BinOp::LtI | BinOp::GtI | BinOp::LeI | BinOp::GeI | BinOp::InI | BinOp::NotInI => {
                unreachable!("compared as their symbols")
            }
            BinOp::Sub | BinOp::Div | BinOp::Rem => {
                let _ = Number::Int(0);
                arithmetic(&left, &right, op)?
            }
        })
    }

    /// The moment `ms` after 1970 UTC, in this computer's local time.
    pub fn date_at(&self, ms: i64) -> crate::clock::Date {
        let system = self.system.clone();
        crate::clock::Date::at(ms, move |secs| system.local_offset(secs))
    }

    /// The time now, in this computer's local time.
    pub fn now(&self) -> crate::clock::Date {
        self.date_at(self.system.now_ms())
    }

    /// The folder stack and folder, as `cd` changes them.
    pub fn change_dir(&mut self, path: &Path) -> Res<()> {
        let target = self.path(&crate::value::path_text(path));
        if !target.is_dir() {
            if crate::value::powershell_text() {
                return fail(format!("Cannot find path '{}' because it does not exist.", crate::value::path_text(&target)));
            }
            return fail(format!("{}: no such folder", path.display()));
        }
        let before = std::mem::replace(&mut self.cwd, target);
        self.set_env("OLDPWD", crate::value::path_text(&before));
        self.set_env("PWD", crate::value::path_text(&self.cwd));
        Ok(())
    }

    pub fn function_names(&self) -> Vec<String> {
        self.functions.keys().cloned().collect()
    }

    pub fn variable_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.scopes.iter().flat_map(|s| s.keys().cloned()).collect();
        names.sort();
        names.dedup();
        names
    }
}

/// What a command's name named, as `resolve` found it.
enum Target2 {
    Builtin(String, builtins::BuiltinFn),
    Function(Rc<FnDef>),
    Script(PathBuf),
    Program(String),
    Missing(String),
}

enum Kind {
    Builtin,
    Other,
}

fn command_kind(name: &str, shell: &Shell) -> Kind {
    if shell.functions.contains_key(name) || builtins::find(name).is_none() { Kind::Other } else { Kind::Builtin }
}

fn chain_negates(chain: &Chain, index: usize) -> bool {
    let pipeline = if index == 0 { &chain.first } else { &chain.rest[index - 1].1 };
    pipeline.negate
}

/// A command's redirections, read.
struct Redirects {
    stdout: Option<(PathBuf, bool)>,
    stderr: ErrTo,
    stderr_file: Option<(PathBuf, bool)>,
    stdin: Option<PathBuf>,
}

impl Shell {
    fn redirects(&mut self, command: &Command) -> Res<Redirects> {
        let mut found = Redirects { stdout: None, stderr: self.errs, stderr_file: None, stdin: None };
        for redirect in &command.redirects {
            let target = match &redirect.target {
                Some(word) => {
                    let text = self.word_text(word)?;
                    Some(if is_null(&text) { PathBuf::from("/dev/null") } else { self.path(&text) })
                }
                None => None,
            };
            let null = target.as_deref() == Some(Path::new("/dev/null"));
            match redirect.what {
                RedirectKind::Out { append } => found.stdout = target.map(|t| (t, append)),
                RedirectKind::Err { append } => {
                    if null {
                        found.stderr = ErrTo::Null;
                    } else {
                        found.stderr = ErrTo::Term;
                        found.stderr_file = target.map(|t| (t, append));
                    }
                }
                RedirectKind::Both { append } => {
                    if null {
                        found.stderr = ErrTo::Null;
                    } else {
                        found.stderr = ErrTo::Out;
                    }
                    found.stdout = target.map(|t| (t, append));
                }
                RedirectKind::ErrToOut => found.stderr = ErrTo::Out,
                RedirectKind::In => found.stdin = target,
            }
        }
        Ok(found)
    }
}

fn is_null(text: &str) -> bool {
    text == "/dev/null" || text.eq_ignore_ascii_case("nul") || text == "$null"
}

fn open_output(path: &Path, append: bool) -> Res<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true);
    if append {
        options.append(true);
    } else {
        options.write(true).truncate(true);
    }
    options.open(path).map_err(|e| Flow::Fail(format!("{}: {e}", path.display())))
}

fn output_file(path: &Path, append: bool) -> Res<Output> {
    if path == Path::new("/dev/null") {
        return Ok(Output::Null);
    }
    open_output(path, append).map(Output::File)
}

fn read_input_file(path: &Path) -> Res<Vec<Value>> {
    let text = std::fs::read_to_string(path).map_err(|e| Flow::Fail(format!("{}: {e}", path.display())))?;
    Ok(text.lines().map(|l| Value::Str(l.to_string())).collect())
}

/// A line shown, ended once: text that already ends its line (a file's, read whole) isn't given another.
fn with_line_end(mut line: String) -> String {
    if !line.ends_with('\n') {
        line.push('\n');
    }
    line
}

/// Values as the text a program reads: a line each.
pub fn values_text(values: &[Value]) -> String {
    let mut lines = Vec::new();
    for value in values {
        value.display_lines(&mut lines);
    }
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

/// Arguments with each thing a splat gave whole (`Given`) as a built-in command's words.
pub(crate) fn plain_words(args: Vec<Value>, bare: Vec<bool>) -> (Vec<Value>, Vec<bool>) {
    args.into_iter()
        .zip(bare.into_iter().chain(std::iter::repeat(false)))
        .flat_map(|(value, bare)| match crate::value::Given::of(&value) {
            Some(given) => given.words(),
            None => vec![(value, bare)],
        })
        .unzip()
}

/// Whether a program's argument is a parameter's name to the PowerShell script it's given to, as `pwsh -File` reads it.
fn names_parameter(text: &str) -> bool {
    text.strip_prefix('-').is_some_and(|name| name.starts_with(|c: char| c.is_alphabetic() || c == '_'))
}

/// An argument no parameter takes as $args holds it, with whether it's a parameter's name: `-m:2` is `-m:` and `2`.
fn left_apart(value: Value, named: bool) -> Vec<(Value, bool)> {
    if let Some(given) = crate::value::Given::of(&value) {
        return match given {
            crate::value::Given::Pair(name, value) => vec![(Value::Str(format!("-{name}:")), true), (value, false)],
            given => given.words(),
        };
    }
    match &value {
        Value::Str(text) if named && !text.starts_with("--") => match text.split_once(':') {
            Some((name, rest)) if !rest.is_empty() => vec![(Value::Str(format!("{name}:")), true), (Value::Str(rest.to_string()), false)],
            _ => vec![(value, true)],
        },
        _ => vec![(value, false)],
    }
}

/// A function's or script's $args: what no parameter took, knowing which are parameters' names. `started`: the script
/// was started by its program's arguments, where pwsh takes the colon off a name.
fn args_value(left: Vec<(Value, bool)>, started: bool) -> Value {
    let mut names = Vec::new();
    let values: Vec<Value> = left
        .into_iter()
        .map(|(value, named)| match value {
            Value::Str(text) if named => {
                let text = if started { text.trim_end_matches(':').to_string() } else { text };
                names.push(text.clone());
                Value::Str(text)
            }
            other => other,
        })
        .collect();
    let mut items = crate::value::Items::from(values);
    items.names = (!names.is_empty() && crate::value::powershell_text()).then(|| names.into());
    Value::List(crate::value::shared(items))
}

/// A program's arguments as the texts it's given. In a translated script a bare `-name:` and the value after it are one
/// (`-m:2`), as they were written: as pwsh does with `-name:$value`, a list gives one for each item, and null none.
/// What a function passes on is given as pwsh gives it, whatever it loses: `dotnet @args` gets only `2` of a bare
/// `-m:2`, so a script that works here works in pwsh (2026-12-15). `bare`: which were written bare, when known.
fn program_texts(args: Vec<Value>, bare: Option<&[bool]>) -> Vec<String> {
    let mut texts = Vec::new();
    let mut args = args.into_iter().enumerate();
    while let Some((at, arg)) = args.next() {
        let written = bare.is_none_or(|bare| bare.get(at).copied().unwrap_or(false));
        match crate::value::Given::of(&arg) {
            // (A hashtable's are `-name:value`, as pwsh writes them)
            Some(crate::value::Given::Pair(name, value)) if crate::value::powershell_text() => {
                let mut values = Vec::new();
                program_args(value, &mut values);
                texts.extend(values.into_iter().map(|value| format!("-{name}:{value}")));
                continue;
            }
            // (pwsh passes on the value of $args' `-m:2` without its name)
            Some(crate::value::Given::Word(_, Some(value))) => {
                program_args(value, &mut texts);
                continue;
            }
            Some(given) => {
                given.words().into_iter().for_each(|(word, _)| program_args(word, &mut texts));
                continue;
            }
            None => {}
        }
        let name = match &arg {
            Value::Str(text) if written && crate::value::powershell_text() && text.len() > 2 && text.ends_with(':') && text.starts_with('-') && !text.starts_with("--") => text.clone(),
            _ => {
                program_args(arg, &mut texts);
                continue;
            }
        };
        match args.next() {
            Some((_, value)) => {
                let mut values = Vec::new();
                program_args(value, &mut values);
                texts.extend(values.into_iter().map(|value| format!("{name}{value}")));
            }
            None => texts.push(name),
        }
    }
    texts
}

/// A value as a program's arguments: a list as one each, null as none.
fn program_args(value: Value, texts: &mut Vec<String>) {
    // (A list holding itself gives its items once: where it's met again, as its type's name)
    let Some(_walking) = crate::value::walk_into("program-args", &value) else {
        texts.push("System.Object[]".into());
        return;
    };
    match value {
        Value::Null => {}
        // (A list in a list is one argument, its items with spaces between, as pwsh gives it)
        Value::List(items) if crate::value::powershell_text() => {
            for item in owned(items) {
                match item {
                    Value::Null => {}
                    Value::List(_) => texts.push(item.to_text()),
                    other => texts.push(other.to_text()),
                }
            }
        }
        Value::List(items) => owned(items).into_iter().for_each(|item| program_args(item, texts)),
        other => texts.push(other.to_text()),
    }
}

/// A value with its text in small letters (a list's and a map's keys and values too, a file as its path), for
/// comparing ignoring case.
pub fn fold_case(value: Value) -> Value {
    fold_case_within(value, &mut Vec::new())
}

/// `fold_case` inside the lists and maps `within`: one holding itself (as a translated script's can) is kept as it is
/// there, rather than folded without end.
fn fold_case_within(value: Value, within: &mut Vec<*const ()>) -> Value {
    let at = match &value {
        Value::List(items) => Rc::as_ptr(items).cast::<()>(),
        Value::Map(map) => Rc::as_ptr(map).cast::<()>(),
        _ => std::ptr::null(),
    };
    if !at.is_null() && within.contains(&at) {
        return value;
    }
    within.push(at);
    let folded = match value {
        Value::Str(s) => Value::Str(s.to_lowercase()),
        Value::File(f) => Value::Str(crate::value::path_text(&f.path).to_lowercase()),
        Value::List(items) => Value::list(items.borrow().iter().map(|item| fold_case_within(item.clone(), within)).collect()),
        // (A translated script's hashtable or object is equal only to itself, so it's kept as it is, not copied)
        Value::Map(map) if crate::value::powershell_text() => Value::Map(map),
        Value::Map(map) => {
            let map = map.borrow();
            Value::map(Map(map.0.iter().map(|(k, v)| (k.to_lowercase(), fold_case_within(v.clone(), within))).collect(), map.1))
        }
        other => other,
    };
    within.pop();
    folded
}

/// Sets a variable in a scope, its name copied only when it's new there.
fn put(scope: &mut HashMap<String, Value>, name: &str, value: Value) {
    match scope.get_mut(name) {
        Some(slot) => *slot = value,
        None => {
            scope.insert(name.to_string(), value);
        }
    }
}

/// Output as one value: none as null, one as itself, several as a list.
pub fn collapse(mut values: Vec<Value>) -> Value {
    match values.len() {
        0 => Value::Null,
        1 => values.pop().expect("one"),
        _ => Value::list(values),
    }
}

fn arithmetic(left: &Value, right: &Value, op: BinOp) -> Res<Value> {
    use crate::value::Number::Int;
    let (Some(a), Some(b)) = (left.as_number(), right.as_number()) else {
        return Err(Flow::Error(format!(
            "can't {} a {} and a {}",
            match op {
                BinOp::Add => "add",
                BinOp::Sub => "subtract",
                BinOp::Mul => "multiply",
                BinOp::Div => "divide",
                _ => "take the remainder of",
            },
            left.type_name(),
            right.type_name()
        )));
    };
    // (A whole number divided by zero; a translated script's fails as PowerShell's does)
    if matches!(op, BinOp::Div | BinOp::Rem) && b.as_f64() == 0.0 {
        let message = if crate::value::powershell_text() { "Attempted to divide by zero." } else { "can't divide by zero" };
        return Err(Flow::Error(message.into()));
    }
    Ok(match (a, b, op) {
        (Int(x), Int(y), BinOp::Add) => x.checked_add(y).map(Value::Int).unwrap_or(Value::Float(x as f64 + y as f64)),
        (Int(x), Int(y), BinOp::Sub) => x.checked_sub(y).map(Value::Int).unwrap_or(Value::Float(x as f64 - y as f64)),
        (Int(x), Int(y), BinOp::Mul) => x.checked_mul(y).map(Value::Int).unwrap_or(Value::Float(x as f64 * y as f64)),
        // (The smallest whole number divided by -1 has no whole answer: it's a float, not a panic)
        (Int(x), Int(y), BinOp::Div) if x.checked_rem(y) == Some(0) && x.checked_div(y).is_some() => Value::Int(x / y),
        (Int(x), Int(y), BinOp::Rem) if x.checked_rem(y).is_some() => Value::Int(x % y),
        (Int(_), Int(-1), BinOp::Rem) => Value::Int(0),
        (x, y, op) => {
            let (x, y) = (x.as_f64(), y.as_f64());
            Value::Float(match op {
                BinOp::Add => x + y,
                BinOp::Sub => x - y,
                BinOp::Mul => x * y,
                BinOp::Div => x / y,
                _ => x % y,
            })
        }
    })
}

/// How a change to a variable, or to a part of it, is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// As `let` makes it: `+=` on a list held elsewhere too gives a new list, as PowerShell's `+=` makes a new array
    Let,
    /// As a .NET collection's own methods change it (`var-set`): the list or map itself, so in a translated script
    /// every copy holding it sees it; `=` with a list or map puts its items in place of the ones there
    InPlace,
}

/// Sets the part of `root` that `path` names, applying `op`.
fn set_path(root: &mut Value, path: &[Value], op: AssignOp, value: Value, how: Change) -> Res<()> {
    let Some((first, rest)) = path.split_first() else {
        return set_whole(root, op, value, how);
    };
    if matches!(root, Value::Null) {
        *root = Value::map(Map::new());
    }
    // (In a translated script a list or map met on the way is changed where it is, for every copy holding it; it's
    // taken from the one holding it before it's changed, so a map holding itself can be changed too)
    let take_out = |child: &Value| !rest.is_empty() && matches!(child, Value::List(_) | Value::Map(_)) && crate::value::changes_shared();
    let mut next = match root {
        Value::Map(held) => {
            crate::value::unshared(held);
            let mut map = held.borrow_mut();
            let key = first.to_text();
            // (The entry changed where it is: the exact key, else one differing only in case, else a new one)
            let key = match map.0.iter().any(|(k, _)| k.eq_ignore_ascii_case(&key)) {
                true => key,
                false => crate::value::powershell_name(&map, &key).map(str::to_string).unwrap_or(key),
            };
            let at = map.0.iter().position(|(k, _)| *k == key).or_else(|| map.0.iter().position(|(k, _)| k.eq_ignore_ascii_case(&key)));
            match at {
                Some(at) if take_out(&map.0[at].1) => map.0[at].1.clone(),
                Some(at) => return set_path(&mut map.0[at].1, rest, op, value, how),
                None => {
                    let mut child = Value::Null;
                    set_path(&mut child, rest, op, value, how)?;
                    map.0.push((key, child));
                    return Ok(());
                }
            }
        }
        Value::List(held) => {
            crate::value::unshared(held);
            let mut items = held.borrow_mut();
            let Some(i) = first.as_int() else { return Err(Flow::Error("a list's index is a number".into())) };
            let i = if i < 0 { items.len() as i64 + i } else { i };
            let Some(at) = usize::try_from(i).ok().filter(|at| *at < items.len()) else {
                // (A translated script's index past the end fails as .NET's does: an array's bounds, a list's index)
                if crate::value::powershell_text() {
                    let array = items.kind.as_deref().is_none_or(|k| k.ends_with("[]"));
                    return Err(Flow::Error(crate::builtins::dotnet::index_failure(array)));
                }
                return Err(Flow::Error(format!("index {i} is outside the list")));
            };
            if !take_out(&items[at]) {
                return set_path(&mut items[at], rest, op, value, how);
            }
            items[at].clone()
        }
        other => return Err(Flow::Error(format!("can't set a part of a {}", other.type_name()))),
    };
    set_path(&mut next, rest, op, value, how)
}

/// Sets or changes a whole value (a variable's, or a part of one), applying `op`.
fn set_whole(root: &mut Value, op: AssignOp, value: Value, how: Change) -> Res<()> {
    let new = match op {
        AssignOp::Set => match (&mut *root, value) {
            // (A collection's Clear, Sort, Remove and the like: its items replaced where it is)
            (Value::List(held), Value::List(items)) if how == Change::InPlace => {
                // (Its items replaced, it stays the collection it is)
                let items = items.borrow().to_vec();
                crate::value::unshared(held);
                held.borrow_mut().values = items;
                return Ok(());
            }
            (Value::Map(held), Value::Map(map)) if how == Change::InPlace => {
                // (Its entries replaced, it stays the kind of map it is: a hashtable, an ordered dictionary ...)
                let map = map.borrow().0.clone();
                crate::value::unshared(held);
                held.borrow_mut().0 = map;
                return Ok(());
            }
            (_, value) => value,
        },
        AssignOp::Add => {
            if let Value::List(held) = root {
                let more = match &value {
                    Value::List(items) => items.borrow().to_vec(),
                    other => vec![other.clone()],
                };
                // (Added where it is when nothing else holds it, or by a collection's Add; else a new list, as
                // PowerShell's += makes a new array and leaves the one other variables hold as it was)
                if how == Change::InPlace || Rc::strong_count(held) == 1 {
                    crate::value::unshared(held);
                    held.borrow_mut().extend(more);
                } else {
                    let mut items = held.borrow().to_vec();
                    items.extend(more);
                    *root = Value::list(items);
                }
                return Ok(());
            }
            let current = std::mem::replace(root, Value::Null);
            match (current, value) {
                (Value::Str(a), b) => Value::Str(a + &b.to_text()),
                (Value::Null, b) => b,
                // (A failure leaves the value as it was)
                (a, b) => match arithmetic(&a, &b, BinOp::Add) {
                    Ok(sum) => sum,
                    Err(e) => {
                        *root = a;
                        return Err(e);
                    }
                },
            }
        }
        AssignOp::Sub => arithmetic(root, &value, BinOp::Sub)?,
        AssignOp::Mul => arithmetic(root, &value, BinOp::Mul)?,
        AssignOp::Div => arithmetic(root, &value, BinOp::Div)?,
    };
    *root = new;
    Ok(())
}

/// Whether two environment variable names are one, in any case or exactly.
fn same_env_name(any_case: bool, a: &str, b: &str) -> bool {
    if any_case { a.eq_ignore_ascii_case(b) } else { a == b }
}

/// A path without `.` and with `..` taken back, as text would read it (links aren't followed).
pub fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut parts: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => parts.push(component),
            },
            other => parts.push(other),
        }
    }
    let mut normalized = PathBuf::new();
    for part in parts {
        normalized.push(part.as_os_str());
    }
    if normalized.as_os_str().is_empty() { PathBuf::from(".") } else { normalized }
}

/// The processor's architecture as .NET names it (X64, Arm64, X86, Arm), as `$arch` gives it.
pub fn arch_name() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "X64",
        "aarch64" => "Arm64",
        "x86" => "X86",
        "arm" => "Arm",
        other => other,
    }
}

/// The operating system's name, as `$os` gives it.
/// Whether a path starts with a drive of the computer running proxsh (`C:`), which only Windows has: its own real
/// path, whatever computer is played.
pub fn host_drive(text: &str) -> bool {
    let mut chars = text.chars();
    cfg!(windows)
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.next() == Some(':')
        && matches!(chars.next(), None | Some('\\' | '/'))
        && Path::new(&format!("{}\\", &text[..2])).exists()
}

pub fn os_name() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// PowerShell's message for a command it can't find.
pub fn not_recognized(name: &str) -> String {
    format!(
        "The term '{name}' is not recognized as a name of a cmdlet, function, script file, or executable program.\nCheck the spelling of the name, or if a path was included, verify that the path is correct and try again."
    )
}

/// What Proxy Terminal's Pester runner asks of the shell: a test file's scopes and frame, its functions kept and put
/// back, and where it is.
impl Shell {
    /// Runs as a `try` runs, a missing command stopping it (a Pester test, Should -Throw's block, and a [ValidateScript()]).
    pub(crate) fn as_try<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        self.trying += 1;
        let result = run(self);
        self.trying -= 1;
        result
    }
}

#[cfg(feature = "pester")]
impl Shell {
    /// Starts running a test file's blocks as its script runs (its frame, so `$PSScriptRoot` is its folder, and a
    /// scope of its own); gives what to hand `leave_file`.
    pub(crate) fn enter_file(&mut self, path: &Path, lines: Option<LineMap>, powershell: bool) -> bool {
        self.scopes.push(HashMap::new());
        let scope = self.scopes.len() - 1;
        self.frames.push(Frame { path: Some(path.to_path_buf()), lines, args: Vec::new(), named: Vec::new(), started: false, scope });
        crate::value::set_powershell_text(powershell)
    }

    pub(crate) fn leave_file(&mut self, was: bool) {
        crate::value::set_powershell_text(was);
        self.frames.pop();
        self.scopes.pop();
    }

    /// A scope of its own for a block or test, its variables gone with it.
    pub(crate) fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    pub(crate) fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    /// The functions defined, to put back once a block or test that may define its own ends (Pester's are scoped).
    pub(crate) fn kept_functions(&self) -> HashMap<String, Rc<FnDef>> {
        self.functions.clone()
    }

    pub(crate) fn put_back_functions(&mut self, functions: HashMap<String, Rc<FnDef>>) {
        self.functions = functions;
    }

    /// The script running and the line written in it of the statement running (its PowerShell line, translated).
    pub(crate) fn place(&self) -> (Option<PathBuf>, usize) {
        let frame = self.frames.iter().rev().find(|f| f.path.is_some());
        let map = frame.and_then(|f| f.lines.clone());
        (frame.and_then(|f| f.path.clone()), source_line(map.as_deref().map(Vec::as_slice), self.line))
    }

    /// Whether the shell writes in color.
    pub(crate) fn colored(&self) -> bool {
        self.color
    }
}

/// A script file read, translated from PowerShell when it ends in `.ps1`.
/// Whether a script is PowerShell's, run translated.
pub fn is_powershell(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ps1") || e.eq_ignore_ascii_case("psm1"))
}

/// For each line of a translated script, the PowerShell line it came from.
pub type LineMap = Rc<Vec<usize>>;

/// The line written in a script for a line of what runs: its PowerShell line, for a translated script.
fn source_line(map: Option<&[usize]>, line: usize) -> usize {
    match map.and_then(|lines| lines.get(line.checked_sub(1)?)) {
        Some(&written) if written > 0 => written,
        _ => line,
    }
}

/// A script read and parsed.
#[derive(Debug)]
pub struct Script {
    pub block: Block,
    /// For a translated one, the PowerShell line each of its lines came from
    pub lines: Option<LineMap>,
    /// Whether it runs with PowerShell's behaviors: a `.ps1`, or a script marked as translated from one
    /// (`translate::POWERSHELL_MARK`)
    pub powershell: bool,
}

thread_local! {
    /// Whether the program was started with -NonInteractive (on the thread its shell runs on)
    static NON_INTERACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The -ExecutionPolicy the program was given, for PowerShell when it runs a script instead
    static EXECUTION_POLICY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// Whether the program is one with Proxy Terminal in it, started as it with --proxy-terminal (Task Proxy)
    static HOSTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Sets whether the program was started with -NonInteractive, so nothing is asked for: for the shells run on this
/// thread, as the program's arguments are read on the thread its shell runs on.
pub fn set_non_interactive(on: bool) {
    NON_INTERACTIVE.with(|cell| cell.set(on));
}

/// Keeps the -ExecutionPolicy the program was given.
pub fn set_execution_policy(policy: &str) {
    EXECUTION_POLICY.with(|cell| *cell.borrow_mut() = Some(policy.to_string()));
}

/// Keeps that the program was started with --proxy-terminal, as one with Proxy Terminal in it is.
pub fn set_hosted() {
    HOSTED.with(|cell| cell.set(true));
}

/// A program's arguments, with --proxy-terminal first when it's this one, hosting Proxy Terminal, given PowerShell's:
/// a script that runs another with the PowerShell running it (`(Get-Process -Id $PID).Path`) means Proxy Terminal, not
/// the program it's in (`own`).
fn hosted_args(program: &str, mut args: Vec<String>, own: Option<PathBuf>) -> Vec<String> {
    let switch = |arg: &str| ["-noprofile", "-noninteractive", "-nologo", "-file", "-command", "-executionpolicy"].contains(&arg.to_lowercase().as_str());
    if own.is_some_and(|own| own == Path::new(program)) && args.first().is_some_and(|arg| switch(arg)) {
        args.insert(0, "--proxy-terminal".into());
    }
    args
}

/// Whether the program was started with -NonInteractive.
pub fn non_interactive() -> bool {
    NON_INTERACTIVE.with(std::cell::Cell::get)
}

/// A script's text, as PowerShell reads a script file: UTF-8 (its byte order mark left out), or UTF-16 with its byte
/// order mark; bytes that aren't UTF-8 are read as the character that stands for one that can't be read, where
/// reading the file stopped at them (2026-12-11: a script with one Windows-1252 é wasn't run at all).
pub fn read_script(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| if le { u16::from_le_bytes(*c) } else { u16::from_be_bytes(*c) }).collect();
        String::from_utf16_lossy(&units)
    };
    Ok(match bytes.as_slice() {
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xff, 0xfe, rest @ ..] => utf16(rest, true),
        [0xfe, 0xff, rest @ ..] => utf16(rest, false),
        _ => match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        },
    })
}

/// What runs a script: this shell, or PowerShell (its program).
enum Ready {
    Script(Script),
    Pwsh(String),
}

/// What a script's translation refused, a line each, with the script's name when it isn't the one being run.
fn problem_lines(refused: &crate::translate::Refused, path: Option<&Path>) -> Vec<String> {
    let named = path.map(|path| format!("{}, ", path.display())).unwrap_or_default();
    refused.problems.iter().map(|p| if p.line > 0 { format!("{named}line {}: {}", p.line, p.what) } else { format!("{named}{}", p.what) }).collect()
}

/// PowerShell's own switches for running something in place of this.
fn pwsh_switches() -> Vec<String> {
    let mut switches = vec!["-NoProfile".to_string()];
    switches.extend(non_interactive().then(|| "-NonInteractive".to_string()));
    if let Some(policy) = EXECUTION_POLICY.with(|cell| cell.borrow().clone()) {
        switches.extend(["-ExecutionPolicy".to_string(), policy]);
    }
    switches
}

/// A value written as PowerShell.
fn powershell_literal(value: &Value, depth: usize) -> String {
    if depth > 32 {
        return "$null".into();
    }
    match value {
        Value::Null => "$null".into(),
        Value::Bool(true) => "$true".into(),
        Value::Bool(false) => "$false".into(),
        Value::Int(_) | Value::Float(_) => format!("({})", value.to_text()),
        Value::List(items) => format!("@({})", items.borrow().iter().map(|item| powershell_literal(item, depth + 1)).collect::<Vec<_>>().join(", ")),
        Value::Map(map) => {
            let map = map.borrow();
            let entries: Vec<String> = map.0.iter().map(|(key, value)| format!("{} = {}", powershell_literal(&Value::Str(key.clone()), depth), powershell_literal(value, depth + 1))).collect();
            format!("{}@{{ {} }}", if map.1.is_table() { "" } else { "[pscustomobject]" }, entries.join("; "))
        }
        // (PowerShell reads a curly quote as a straight one)
        other => {
            let text: String = other.to_text().chars().flat_map(|c| std::iter::repeat_n(c, if matches!(c, '\'' | '\u{2018}'..='\u{201b}') { 2 } else { 1 })).collect();
            format!("'{text}'")
        }
    }
}

/// A script read and parsed, a `.ps1` translated.
pub fn load_script(path: &Path) -> Result<Script, String> {
    load_script_as(path, is_powershell(path))
}

/// A script read as `load_script` reads it, translated from PowerShell when `is_ps1`, whatever its name: what isn't
/// translated fails where it's reached (`translate::powershell_to_run`).
pub fn load_script_as(path: &Path, is_ps1: bool) -> Result<Script, String> {
    load_script_with(path, is_ps1, true)
}

/// A script read as `load_script` reads it, but a `.ps1` with anything that isn't translated refused: for a program
/// that hands such a script to PowerShell itself (Pester's runner hands its test files so).
pub fn load_script_whole(path: &Path) -> Result<Script, String> {
    load_script_with(path, is_powershell(path), false)
}

fn load_script_with(path: &Path, is_ps1: bool, put_off: bool) -> Result<Script, String> {
    let text = read_script(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (source, lines, powershell) = if is_ps1 {
        let translate = if put_off { crate::translate::powershell_to_run } else { crate::translate::powershell };
        let translated = translate(&text).map_err(|refused| format!("can't run {} without PowerShell: {}", path.display(), refused))?;
        (translated.text, Some(translated.lines), true)
    } else {
        let marked = crate::translate::marks_powershell(&text);
        (text, None, marked)
    };
    parsed(path, source, lines, powershell)
}

/// A script's text in Proxy Terminal's language, parsed. `lines`: for one translated, the lines its own came from.
fn parsed(path: &Path, source: String, lines: Option<Vec<usize>>, powershell: bool) -> Result<Script, String> {
    let is_ps1 = lines.is_some();
    crate::parser::parse(&source).map(|block| Script { block, lines: lines.map(Rc::new), powershell }).map_err(|e| {
        if is_ps1 {
            format!("{} translated to text Proxy Terminal can't read ({e}); this is a bug in the translator", path.display())
        } else {
            format!("{}: {e}", path.display())
        }
    })
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
