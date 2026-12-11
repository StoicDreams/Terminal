//! Background jobs, as PowerShell's Start-Job and Start-ThreadJob run them: a script run in a shell of its own on a
//! thread of its own, its output kept until received.

use super::{Args, Call, failed, subjects};
use crate::shell::{Config, Flow, Out, Res, Shell, Term};
use crate::value::{FileInfo, Map, MapKind, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// A value that can cross to another thread: a value without its shared parts.
#[derive(Clone, Debug)]
pub enum Plain {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    /// A list's items, and the .NET collection it stands for (none for an array)
    List(Vec<Plain>, Option<String>),
    Map(Vec<(String, Plain)>, MapKind),
    File(FileInfo),
    /// A block, by its text
    Block(String),
    Date(crate::clock::Date),
    Span(f64),
    Version(Vec<i64>),
}

impl Plain {
    pub fn from(value: &Value) -> Self {
        // (A list or map holding itself is carried once: where it's met again, as its type's name)
        let Some(_walking) = crate::value::walk_into("plain", value) else {
            return Plain::Str(match value {
                Value::Map(map) => map.borrow().1.type_name().into(),
                _ => "System.Object[]".into(),
            });
        };
        match value {
            Value::Null => Plain::Null,
            Value::Bool(b) => Plain::Bool(*b),
            Value::Int(n) => Plain::Int(*n),
            Value::Float(f) => Plain::Float(*f),
            Value::Str(s) => Plain::Str(s.clone()),
            Value::List(items) => Plain::List(items.borrow().iter().map(Plain::from).collect(), items.borrow().kind.as_deref().map(str::to_string)),
            Value::Map(map) => Plain::Map(map.borrow().0.iter().map(|(k, v)| (k.clone(), Plain::from(v))).collect(), map.borrow().1),
            Value::File(file) => Plain::File((**file).clone()),
            Value::Block(block) => Plain::Block(block.source.clone()),
            Value::Date(date) => Plain::Date(*date),
            Value::Span(secs) => Plain::Span(*secs),
            Value::Version(numbers) => Plain::Version(numbers.clone()),
        }
    }

    pub fn value(self) -> Value {
        match self {
            Plain::Null => Value::Null,
            Plain::Bool(b) => Value::Bool(b),
            Plain::Int(n) => Value::Int(n),
            Plain::Float(f) => Value::Float(f),
            Plain::Str(s) => Value::Str(s),
            Plain::List(items, None) => Value::list(items.into_iter().map(Plain::value).collect()),
            Plain::List(items, Some(kind)) => Value::collection(items.into_iter().map(Plain::value).collect(), &kind),
            Plain::Map(entries, kind) => Value::map(Map(entries.into_iter().map(|(k, v)| (k, v.value())).collect(), kind)),
            Plain::File(file) => Value::File(std::rc::Rc::new(file)),
            // (A block read again from its text; text when it can't be)
            Plain::Block(source) => match crate::parser::parse(&source) {
                Ok(mut block) => {
                    block.source = source;
                    Value::Block(std::rc::Rc::new(block))
                }
                Err(_) => Value::Str(source),
            },
            Plain::Date(date) => Value::Date(date),
            Plain::Span(secs) => Value::Span(secs),
            Plain::Version(numbers) => Value::Version(numbers),
        }
    }
}

/// What a job has put out, in order: values, text written to the terminal, and errors.
#[derive(Clone, Debug)]
enum Item {
    Value(Plain),
    Text(String),
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Running,
    Completed,
    Failed,
    Stopped,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Running => "Running",
            State::Completed => "Completed",
            State::Failed => "Failed",
            State::Stopped => "Stopped",
        }
    }
}

/// A job: its script running on a thread, and what it has put out.
pub struct Job {
    id: u32,
    name: String,
    thread: bool,
    command: String,
    state: Arc<Mutex<State>>,
    items: Arc<Mutex<Vec<Item>>>,
    received: usize,
    /// Set once the job is stopped, and kept so (its shell's own interrupt is cleared each time it's seen)
    halted: Arc<AtomicBool>,
    /// The job's shell's interrupt, and whether its thread has ended
    interrupt: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    /// Its thread, which the tests wait on to see it end
    #[cfg_attr(not(test), allow(dead_code))]
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Job {
    /// A job let go (its shell ended) is stopped, so its thread doesn't run on unseen.
    fn drop(&mut self) {
        self.halt();
    }
}

/// Output written by the job's shell to the terminal, kept as its items in order.
struct ItemWriter {
    items: Arc<Mutex<Vec<Item>>>,
    error: bool,
}

impl std::io::Write for ItemWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let text = String::from_utf8_lossy(buf).into_owned();
        if let Ok(mut items) = self.items.lock() {
            items.push(if self.error { Item::Error(text) } else { Item::Text(text) });
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Job {
    /// Stops the job, as Stop-Job does. Its shell is interrupted again and again until its thread ends, so a script
    /// that catches the interruption (a `try` in a loop, as a retrying job has) still stops.
    fn halt(&self) {
        if let Ok(mut state) = self.state.lock()
            && *state == State::Running
        {
            *state = State::Stopped;
        }
        if self.done.load(Ordering::SeqCst) || self.halted.swap(true, Ordering::SeqCst) {
            return;
        }
        let (interrupt, done) = (self.interrupt.clone(), self.done.clone());
        interrupt.store(true, Ordering::SeqCst);
        let _ = std::thread::Builder::new().name(format!("stopping job {}", self.id)).spawn(move || {
            while !done.load(Ordering::SeqCst) {
                interrupt.store(true, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
    }

    fn state(&self) -> State {
        self.state.lock().map(|s| *s).unwrap_or(State::Failed)
    }

    fn more(&self) -> bool {
        self.items.lock().map(|items| items.len() > self.received).unwrap_or(false)
    }

    /// The job as PowerShell shows one.
    fn object(&self) -> Value {
        let mut map = Map::new();
        map.insert("Id", Value::Int(i64::from(self.id)));
        map.insert("Name", Value::Str(self.name.clone()));
        map.insert("PSJobTypeName", Value::from(if self.thread { "ThreadJob" } else { "BackgroundJob" }));
        map.insert("State", Value::from(self.state().name()));
        map.insert("HasMoreData", Value::Bool(self.more()));
        map.insert("Location", Value::from(if self.thread { "PowerShell" } else { "localhost" }));
        map.insert("Command", Value::Str(self.command.clone()));
        map.insert("PSView", Value::list([6, 15, 15, 13, 15, 20, 0].iter().map(|w| Value::Int(*w)).collect()));
        Value::map(map)
    }
}

/// What a job's thread is given: its shell's start, script, variables and arguments, and what it shares with the
/// shell that started it.
struct JobRun {
    config: Config,
    script: String,
    using: Vec<(String, Plain)>,
    args: Vec<Plain>,
    powershell: bool,
    items: Arc<Mutex<Vec<Item>>>,
    state: Arc<Mutex<State>>,
    halted: Arc<AtomicBool>,
    interrupt: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

/// Runs a job's script in a shell of its own, each statement's output kept as it finishes.
fn run_job(run: JobRun) {
    let JobRun { config, script, using, args, powershell, items, state, halted, interrupt, done } = run;
    crate::value::set_powershell_text(powershell);
    let mut shell = Shell::new(config);
    shell.interrupted = interrupt;
    // (A program the job is waiting for is ended when the job is stopped, or its shell let go, not left running on)
    shell.cancel = Some(crate::system::Cancel::from_flag(halted.clone()));
    for (name, value) in using {
        shell.set_var(&name, value.value());
    }
    shell.set_arg_values(args.into_iter().map(Plain::value).collect());
    let failed = |items: &Arc<Mutex<Vec<Item>>>, message: String| {
        if let Ok(mut items) = items.lock() {
            items.push(Item::Error(format!("{message}\n")));
        }
        State::Failed
    };
    let end = match crate::parser::parse(&script) {
        Err(error) => failed(&items, error.to_string()),
        Ok(block) => {
            let mut end = State::Completed;
            for stmt in block.stmts {
                if halted.load(Ordering::SeqCst) {
                    break;
                }
                let one = crate::ast::Block { stmts: vec![stmt], source: String::new() };
                let mut out = Out::Capture(Vec::new());
                let result = shell.run_block(&one, &mut out);
                if let (Out::Capture(values), Ok(mut kept)) = (out, items.lock()) {
                    kept.extend(values.iter().map(|v| Item::Value(Plain::from(v))));
                }
                match result {
                    Ok(()) => {}
                    Err(Flow::Exit(_)) => break,
                    Err(Flow::Return(value)) => {
                        if let Ok(mut kept) = items.lock()
                            && !matches!(value, Value::Null)
                        {
                            kept.push(Item::Value(Plain::from(&value)));
                        }
                        break;
                    }
                    Err(_) if halted.load(Ordering::SeqCst) => break,
                    Err(Flow::Interrupted) => {
                        end = State::Stopped;
                        break;
                    }
                    Err(Flow::Error(message) | Flow::Fail(message)) => {
                        end = failed(&items, message);
                        break;
                    }
                    Err(Flow::Break | Flow::Continue) => break,
                }
            }
            end
        }
    };
    if let Ok(mut held) = state.lock()
        && *held == State::Running
    {
        *held = end;
    }
    done.store(true, Ordering::SeqCst);
}

/// The jobs named by values (job objects or ids, or the ones piped), as indexes into the shell's jobs.
fn chosen(shell: &Shell, values: Vec<Value>) -> Res<Vec<usize>> {
    let mut found = Vec::new();
    for value in values {
        let id = match &value {
            Value::Map(map) => map.borrow().get("Id").and_then(Value::as_int),
            other => other.as_int(),
        };
        match id.and_then(|id| shell.jobs.iter().position(|j| i64::from(j.id) == id)) {
            Some(at) => found.push(at),
            None => return failed("job", format!("The command cannot find a job with the job ID {}.", id.map(|i| i.to_string()).unwrap_or_else(|| value.to_text()))),
        }
    }
    Ok(found)
}

/// `job start|get|wait|receive|stop|remove ...`: PowerShell's jobs. `start [--thread] [--name n] [--dir folder]
/// [--using map] [--args list] [--command text] script` runs a script on a thread of its own; `get [--id ids] [--name
/// patterns] [--state s]` lists them; `wait [--timeout secs] [--any]`, `receive [--wait] [--keep] [--auto-remove]`,
/// `stop [--passthru]` and `remove [--force]` take jobs (or their ids), given or piped.
pub fn job(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("job", call.args, &call.bare, &["thread", "name=", "dir=", "using=", "args=", "command=", "id=", "state=", "timeout=", "any", "wait", "keep", "auto-remove", "force", "passthru"])?;
    let mut rest = args.take_rest();
    let action = if rest.is_empty() { String::new() } else { rest.remove(0).to_text() };
    match action.as_str() {
        "start" => {
            let Some(script) = rest.first().map(Value::to_text) else { return failed("job", "start needs a script") };
            let thread = args.has("thread");
            // (A background job takes two ids, its own and its child's, as PowerShell numbers them)
            let id = shell.next_job_id;
            shell.next_job_id += if thread { 1 } else { 2 };
            let name = args.text("name").unwrap_or_else(|| format!("Job{id}"));
            let using: Vec<(String, Plain)> = match args.value("using") {
                Some(Value::Map(map)) => map.borrow().0.iter().map(|(k, v)| (k.clone(), Plain::from(v))).collect(),
                _ => Vec::new(),
            };
            let job_args: Vec<Plain> = args.value("args").map(|a| a.clone().into_items().iter().map(Plain::from).collect()).unwrap_or_default();
            let cwd = match args.value("dir") {
                Some(dir) => super::path_of(shell, dir)?,
                None => shell.cwd.clone(),
            };
            let (items, state) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(State::Running)));
            let (halted, interrupt, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
            let config = Config {
                system: shell.system.clone(),
                env: shell.env().to_vec(),
                cwd,
                stdout: Term::Writer(crate::system::SharedWriter::new(ItemWriter { items: items.clone(), error: false })),
                stderr: Term::Writer(crate::system::SharedWriter::new(ItemWriter { items: items.clone(), error: true })),
                stdin: false,
                color: false,
            };
            let powershell = crate::value::powershell_text();
            let run = JobRun { config, script, using, args: job_args, powershell, items: items.clone(), state: state.clone(), halted: halted.clone(), interrupt: interrupt.clone(), done: done.clone() };
            let started = std::thread::Builder::new().name(format!("job {id}")).stack_size(crate::cli::STACK_SIZE).spawn(move || run_job(run));
            let handle = match started {
                Ok(handle) => Some(handle),
                Err(e) => return failed("job", format!("the job couldn't be started: {e}")),
            };
            let job = Job { id, name, thread, command: args.text("command").unwrap_or_default(), state, items, received: 0, halted, interrupt, done, handle };
            shell.emit(out, job.object());
            shell.jobs.push(job);
            Ok(())
        }
        "get" => {
            let ids: Vec<i64> = args.value("id").map(|v| v.clone().into_items().iter().filter_map(Value::as_int).collect()).unwrap_or_default();
            let names: Vec<String> = args.value("name").map(|v| v.clone().into_items().iter().map(Value::to_text).collect()).unwrap_or_default();
            let state = args.text("state");
            let objects: Vec<Value> = shell
                .jobs
                .iter()
                .filter(|job| {
                    (ids.is_empty() || ids.contains(&i64::from(job.id)))
                        && (names.is_empty() || names.iter().any(|n| crate::glob::matches(n, &job.name, true)))
                        && state.as_ref().is_none_or(|s| s.eq_ignore_ascii_case(job.state().name()))
                })
                .map(Job::object)
                .collect();
            let any = !objects.is_empty();
            for object in objects {
                shell.emit(out, object);
            }
            if !any && let Some(id) = ids.first() {
                return failed("job", format!("The command cannot find a job with the job ID {id}. Verify the value of the Id parameter and then try the command again."));
            }
            Ok(())
        }
        "wait" | "receive" | "stop" | "remove" => {
            let mut chosen_jobs = chosen(shell, subjects(call.input, rest))?;
            if let Some(names) = args.value("name") {
                let names: Vec<String> = names.clone().into_items().iter().map(Value::to_text).collect();
                chosen_jobs.extend(shell.jobs.iter().enumerate().filter(|(_, j)| names.iter().any(|n| crate::glob::matches(n, &j.name, true))).map(|(i, _)| i));
            }
            if let Some(ids) = args.value("id") {
                chosen_jobs.extend(chosen(shell, ids.clone().into_items())?);
            }
            chosen_jobs.dedup();
            match action.as_str() {
                "wait" => {
                    let timeout = args.number("job", "timeout")?;
                    // (By the computer's clock, as sleep waits: a played one's timeout takes no time)
                    let start = shell.system.now_ms();
                    loop {
                        let done: Vec<usize> = chosen_jobs.iter().copied().filter(|&i| shell.jobs[i].state() != State::Running).collect();
                        let finished = if args.has("any") { !done.is_empty() } else { done.len() == chosen_jobs.len() };
                        if finished {
                            let shown: Vec<usize> = if args.has("any") { done.into_iter().take(1).collect() } else { done };
                            for i in shown {
                                let object = shell.jobs[i].object();
                                shell.emit(out, object);
                            }
                            return Ok(());
                        }
                        let waited = shell.system.now_ms().saturating_sub(start);
                        if timeout.is_some_and(|t| t >= 0 && waited >= t.saturating_mul(1000)) || shell.interrupted.load(Ordering::Relaxed) {
                            return Ok(());
                        }
                        shell.system.sleep(std::time::Duration::from_millis(5));
                    }
                }
                "receive" => {
                    let mut errors = Vec::new();
                    for &i in &chosen_jobs {
                        if args.has("wait") {
                            while shell.jobs[i].state() == State::Running && !shell.interrupted.load(Ordering::Relaxed) {
                                std::thread::sleep(std::time::Duration::from_millis(5));
                            }
                        }
                        let items: Vec<Item> = shell.jobs[i].items.lock().map(|items| items[shell.jobs[i].received..].to_vec()).unwrap_or_default();
                        if !args.has("keep") {
                            shell.jobs[i].received += items.len();
                        }
                        for item in items {
                            match item {
                                Item::Value(value) => shell.emit(out, value.value()),
                                Item::Text(text) => shell.write_out(&text),
                                Item::Error(text) => errors.push(text.trim_end().to_string()),
                            }
                        }
                    }
                    if args.has("auto-remove") {
                        let ids: Vec<u32> = chosen_jobs.iter().map(|&i| shell.jobs[i].id).collect();
                        shell.jobs.retain(|j| !ids.contains(&j.id) || j.state() == State::Running);
                    }
                    // (A job's errors are said here, as Receive-Job says them)
                    match errors.split_last() {
                        Some((last, before)) => {
                            for error in before {
                                shell.write_err(error);
                            }
                            failed("job", last)
                        }
                        None => Ok(()),
                    }
                }
                "stop" => {
                    for &i in &chosen_jobs {
                        shell.jobs[i].halt();
                    }
                    if args.has("passthru") {
                        for &i in &chosen_jobs {
                            let object = shell.jobs[i].object();
                            shell.emit(out, object);
                        }
                    }
                    Ok(())
                }
                _ => {
                    for &i in &chosen_jobs {
                        let job = &shell.jobs[i];
                        if job.state() == State::Running {
                            if !args.has("force") {
                                return failed(
                                    "job",
                                    format!("The command cannot remove the job with the job ID {} because the job is not finished. To remove the job, first stop the job, or use the Force parameter. (Parameter 'Job')", job.id),
                                );
                            }
                            job.halt();
                        }
                    }
                    let ids: Vec<u32> = chosen_jobs.iter().map(|&i| shell.jobs[i].id).collect();
                    shell.jobs.retain(|j| !ids.contains(&j.id));
                    Ok(())
                }
            }
        }
        other => failed("job", format!("no action '{other}' (start, get, wait, receive, stop or remove)")),
    }
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;
