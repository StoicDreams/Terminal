//! The computer: processes (ps, kill, start, wait-pid), the ports listened on, network addresses, the clipboard,
//! web requests, a line typed in, and temporary files.

use super::{Args, Call, failed, subjects};
use crate::shell::{Flow, Out, Res, Shell};
use crate::system::{Captured, Input, Output, ProcessInfo, SharedWriter, Spawn};
use crate::value::{Map, Value};
use std::collections::HashMap;

/// A process as a map, as PowerShell's Get-Process gives one: Id, ProcessName, Path, CommandLine, its Parent (a
/// process too, up to where it can be found) and ParentId.
fn process_value(process: &ProcessInfo, by_id: &HashMap<u32, &ProcessInfo>, depth: usize) -> Value {
    let mut map = Map::new();
    map.insert("Id", Value::Int(i64::from(process.id)));
    map.insert("ProcessName", Value::Str(process.name.clone()));
    map.insert("Name", Value::Str(process.name.clone()));
    map.insert("Path", Value::Str(process.path.clone()));
    map.insert("CommandLine", Value::Str(process.command_line.clone()));
    map.insert("ParentId", Value::Int(i64::from(process.parent)));
    // (As Get-CimInstance Win32_Process names them)
    map.insert("ProcessId", Value::Int(i64::from(process.id)));
    map.insert("ParentProcessId", Value::Int(i64::from(process.parent)));
    let parent = match by_id.get(&process.parent) {
        Some(parent) if depth < 64 && process.parent != process.id => process_value(parent, by_id, depth + 1),
        _ => Value::Null,
    };
    map.insert("Parent", parent);
    Value::map(map)
}

/// The ids named by values: numbers, or processes (maps with an Id).
fn ids_of(name: &str, values: Vec<Value>) -> Res<Vec<u32>> {
    let mut ids = Vec::new();
    for value in values {
        let id = match &value {
            Value::Map(_) => value.field("Id").and_then(|v| v.as_int()),
            other => other.as_int(),
        };
        match id.and_then(|n| u32::try_from(n).ok()) {
            Some(id) => ids.push(id),
            None => return failed(name, format!("'{}' isn't a process id", value.to_text())),
        }
    }
    Ok(ids)
}

/// `ps [--id n] [--name pattern]`: the running processes, as Get-Process (named with * and ? patterns).
pub fn ps(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("ps", call.args, &call.bare, &["id=", "n|name="])?;
    let processes = shell.system.processes().map_err(|e| Flow::Fail(format!("ps: {e}")))?;
    let by_id: HashMap<u32, &ProcessInfo> = processes.iter().map(|p| (p.id, p)).collect();
    let ids = match args.value("id") {
        Some(v) => Some(ids_of("ps", v.clone().into_items())?),
        None => None,
    };
    let names: Vec<String> = args.value("name").map(|v| v.clone().into_items().iter().map(Value::to_text).collect()).unwrap_or_default();
    let mut found = false;
    for process in &processes {
        if ids.as_ref().is_some_and(|ids| !ids.contains(&process.id)) {
            continue;
        }
        if !names.is_empty() && !names.iter().any(|n| crate::glob::matches(n, &process.name, true)) {
            continue;
        }
        found = true;
        shell.emit(out, process_value(process, &by_id, 0));
    }
    if !found && (ids.is_some() || names.iter().any(|n| !crate::glob::is_pattern(n))) {
        return failed("ps", "no process found");
    }
    Ok(())
}

/// The signals by name, with their numbers on Linux and on macOS.
const SIGNALS: &[(&str, i32, i32)] = &[
    ("HUP", 1, 1),
    ("INT", 2, 2),
    ("QUIT", 3, 3),
    ("ABRT", 6, 6),
    ("KILL", 9, 9),
    ("USR1", 10, 30),
    ("USR2", 12, 31),
    ("PIPE", 13, 13),
    ("ALRM", 14, 14),
    ("TERM", 15, 15),
    ("CHLD", 17, 20),
    ("CONT", 18, 19),
    ("STOP", 19, 17),
    ("TSTP", 20, 18),
    ("WINCH", 28, 28),
];

/// A signal by its number or its name (`TERM`, `sigterm`).
fn signal_of(os: &str, text: &str) -> Option<i32> {
    if let Ok(n) = text.parse::<i32>() {
        return (0..=64).contains(&n).then_some(n);
    }
    let name = text.to_uppercase();
    let name = name.strip_prefix("SIG").unwrap_or(&name);
    SIGNALS.iter().find(|(n, ..)| *n == name).map(|(_, linux, macos)| if os == "macos" { *macos } else { *linux })
}

/// `kill ids`: stops processes at once (numbers, or processes from ps), as Stop-Process -Force. `kill -TERM ids`,
/// `kill -15 ids` and `kill -s TERM ids` send them a signal, and `-- -id` is the process group of that id, as the
/// computer's own kill takes them.
pub fn kill(shell: &mut Shell, mut call: Call, _out: &mut Out) -> Res<()> {
    let os = shell.system.os();
    let mut signal = None;
    let first = call.args.first().map(Value::to_text).unwrap_or_default();
    if let Some(name) = first.strip_prefix('-') {
        let (taken, name) = match name {
            "s" | "-signal" => (2, call.args.get(1).map(Value::to_text)),
            name => (1, Some(name.to_string())),
        };
        signal = name.as_deref().and_then(|name| signal_of(os, name));
        if signal.is_none() && taken == 2 {
            return failed("kill", format!("no signal '{}'", name.unwrap_or_default()));
        }
        if signal.is_some() {
            call.args.drain(..taken);
            call.bare.drain(..taken.min(call.bare.len()));
        }
    }
    // (A process group: a number under 0, after the signal or `--`)
    let dashes = call.args.first().is_some_and(|a| matches!(a, Value::Str(s) if s == "--"));
    let mut groups = Vec::new();
    if dashes || signal.is_some() {
        call.args.drain(..usize::from(dashes));
        call.bare.drain(..usize::from(dashes).min(call.bare.len()));
        let group = |a: &Value| a.as_int().filter(|n| *n < -1).and_then(|n| u32::try_from(-n).ok());
        groups = call.args.iter().filter_map(group).collect();
        let kept: Vec<bool> = call.args.iter().map(|a| group(a).is_none()).collect();
        let mut keep = kept.iter();
        call.args.retain(|_| *keep.next().unwrap_or(&true));
        let mut keep = kept.iter();
        call.bare.retain(|_| *keep.next().unwrap_or(&true));
    }
    if signal.is_some() || !groups.is_empty() {
        let signal = signal.unwrap_or(9);
        let ids = ids_of("kill", subjects(call.input, call.args))?;
        if ids.is_empty() && groups.is_empty() {
            return failed("kill", "needs the processes to send the signal to");
        }
        let sent = ids.into_iter().map(|id| (id, false)).chain(groups.into_iter().map(|id| (id, true)));
        let failures: Vec<String> = sent
            .filter_map(|(id, group)| shell.system.signal(id, group, signal).err().map(|e| format!("{}{id}: {e}", if group { "-" } else { "" })))
            .collect();
        return if failures.is_empty() { Ok(()) } else { failed("kill", failures.join("; ")) };
    }
    // (Stop-Process's own ways of naming them, `-Id` and `-Name`, as `kill` is written on Windows)
    for arg in &mut call.args {
        if let Value::Str(text) = arg
            && ["-id", "-name", "-processname", "-force"].iter().any(|own| text.eq_ignore_ascii_case(own))
        {
            *arg = Value::Str(format!("-{}", text.to_lowercase()));
        }
    }
    let args = Args::parse("kill", call.args, &call.bare, &["f|force", "id=", "n|name|processname="])?;
    if args.value("id").is_some() || args.value("name").is_some() {
        let mut ids = args.value("id").map(|v| ids_of("kill", v.clone().into_items())).transpose()?.unwrap_or_default();
        if let Some(names) = args.value("name") {
            let names: Vec<String> = names.clone().into_items().iter().map(Value::to_text).collect();
            let listed = shell.system.processes().map_err(|e| Flow::Fail(format!("kill: {e}")))?;
            let found: Vec<u32> = listed.iter().filter(|p| names.iter().any(|n| crate::glob::matches(n, &p.name, true))).map(|p| p.id).collect();
            if found.is_empty() {
                return failed("kill", format!("no process named {}", names.join(", ")));
            }
            ids.extend(found);
        }
        let failures: Vec<String> = ids.into_iter().filter_map(|id| shell.system.stop(id).err().map(|e| format!("{id}: {e}"))).collect();
        return if failures.is_empty() { Ok(()) } else { failed("kill", failures.join("; ")) };
    }
    // (Nothing piped to it stops nothing, as Stop-Process given an empty pipeline does)
    if args.rest.is_empty() && call.input.is_none() {
        return failed("kill", "needs the processes to stop");
    }
    let ids = ids_of("kill", subjects(call.input, args.rest))?;
    let mut failures = Vec::new();
    for id in ids {
        if let Err(e) = shell.system.stop(id) {
            failures.push(format!("{id}: {e}"));
        }
    }
    if failures.is_empty() { Ok(()) } else { failed("kill", failures.join("; ")) }
}

/// `wait-pid [--timeout secs] ids`: waits until the processes have ended, as Wait-Process.
pub fn wait_pid(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let args = Args::parse("wait-pid", call.args, &call.bare, &["t|timeout="])?;
    if args.rest.is_empty() && call.input.is_none() {
        return failed("wait-pid", "needs the processes to wait for");
    }
    let ids = ids_of("wait-pid", subjects(call.input, args.rest.clone()))?;
    let timeout = args.number("wait-pid", "timeout")?;
    let start = shell.system.now_ms();
    loop {
        // (A program this shell started is asked itself, which also ends it as a child; others by the process list)
        let listed = shell.system.processes().map_err(|e| Flow::Fail(format!("wait-pid: {e}")))?;
        let mut alive = false;
        for id in &ids {
            alive |= match shell.running.get_mut(id) {
                Some(running) => running.try_wait().map_err(|e| Flow::Fail(format!("wait-pid: {e}")))?.is_none(),
                None => listed.iter().any(|p| p.id == *id),
            };
        }
        if !alive {
            return Ok(());
        }
        if timeout.is_some_and(|t| shell.system.now_ms() - start >= t.saturating_mul(1000)) {
            return failed("wait-pid", "the processes are still running");
        }
        // (Ctrl+C stops the script, as it stops Wait-Process, not a failure a `try` takes)
        shell.check_interrupt()?;
        shell.system.sleep(std::time::Duration::from_millis(100));
    }
}

/// A program, found on the PATH, or the error saying it isn't.
pub(super) fn program(shell: &Shell, name: &str, command: &str) -> Res<String> {
    let path = shell.env_var("PATH").unwrap_or_default().to_string();
    match shell.system.find(name, &path, &shell.cwd) {
        Some(found) => Ok(found),
        None => failed(command, format!("needs the program {name}, which isn't installed")),
    }
}

/// Runs a program to its end, giving its exit code, output and errors.
pub(super) fn captured(shell: &Shell, program: String, args: Vec<String>, input: Option<Vec<u8>>) -> Res<(i32, String, String)> {
    let spawn = shell.spawn(program, args);
    let (out, err) = (Captured::default(), Captured::default());
    let stdin = input.map(Input::Bytes).unwrap_or(Input::Null);
    let code = shell
        .system
        .run(&spawn, stdin, Output::Shared(SharedWriter::new(out.clone())), Output::Shared(SharedWriter::new(err.clone())))
        .map_err(|e| Flow::Fail(format!("{}: {e}", spawn.program)))?;
    Ok((code, out.text(), err.text()))
}

/// Options for curl kept off its command line, where every user of the computer can read them in the list of
/// processes (headers with tokens, a user's password, an address with a key in it): a config file of this user's
/// alone in the temporary folder, which curl reads with -K, removed when this is dropped, however the run ends.
pub(super) struct CurlConfig {
    path: std::path::PathBuf,
}

impl CurlConfig {
    /// The file of `name = "value"` lines, each value quoted as curl's config reads it back.
    pub(super) fn new(command: &str, options: &[(&str, String)]) -> Res<Self> {
        let mut text = String::new();
        for (name, value) in options {
            // (No line of a config file can carry one, nor a program's argument)
            if value.contains('\0') {
                return failed(command, format!("'{}' can't hold a NUL", value.escape_debug()));
            }
            text.push_str(name);
            text.push_str(" = \"");
            for c in value.chars() {
                match c {
                    '\\' => text.push_str("\\\\"),
                    '"' => text.push_str("\\\""),
                    '\n' => text.push_str("\\n"),
                    '\r' => text.push_str("\\r"),
                    '\t' => text.push_str("\\t"),
                    '\u{b}' => text.push_str("\\v"),
                    c => text.push(c),
                }
            }
            text.push_str("\"\n");
        }
        let dir = std::env::temp_dir();
        for _ in 0..100 {
            let mut bytes = [0u8; 8];
            super::portable::secure_bytes(&mut bytes).or_else(|e| failed(command, format!("no random name for curl's options: {e}")))?;
            let path = dir.join(format!("proxsh-curl-{:016x}.conf", u64::from_le_bytes(bytes)));
            match private_file(&path) {
                Ok(mut file) => {
                    let config = Self { path };
                    std::io::Write::write_all(&mut file, text.as_bytes()).or_else(|e| failed(command, format!("{}: {e}", config.path.display())))?;
                    return Ok(config);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return failed(command, format!("{}: {e}", dir.display())),
            }
        }
        failed(command, "couldn't make a file of its own for curl's options")
    }

    /// curl's words to read it.
    pub(super) fn words(&self) -> [String; 2] {
        ["-K".into(), crate::value::path_text(&self.path)]
    }
}

impl Drop for CurlConfig {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A new file only this user can read (and nothing there before, nor a link followed).
#[cfg(unix)]
fn private_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// A new file only this user can read: its access list protected from the folder's and given to its owner alone.
#[cfg(windows)]
fn private_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    #[repr(C)]
    struct SecurityAttributes {
        length: u32,
        descriptor: *mut c_void,
        inherit: i32,
    }
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text: *const u16, revision: u32, descriptor: *mut *mut c_void, size: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(name: *const u16, access: u32, share: u32, attributes: *const SecurityAttributes, disposition: u32, flags: u32, template: *mut c_void) -> *mut c_void;
        fn LocalFree(memory: *mut u8) -> *mut u8;
    }
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const CREATE_NEW: u32 = 1;
    const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
    // (D:P, a list not inheriting the folder's; OW, the file's owner, given all access)
    let sddl: Vec<u16> = "D:P(A;;FA;;;OW)".encode_utf16().chain([0]).collect();
    let mut descriptor = std::ptr::null_mut();
    // SAFETY: a NUL-ended string, and a pointer the call fills with a descriptor freed below.
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut descriptor, std::ptr::null_mut()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let attributes = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32, descriptor, inherit: 0 };
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a NUL-ended path and attributes that outlive the call.
    let handle = unsafe { CreateFileW(name.as_ptr(), GENERIC_WRITE, 0, &attributes, CREATE_NEW, FILE_ATTRIBUTE_TEMPORARY, std::ptr::null_mut()) };
    let error = std::io::Error::last_os_error();
    // SAFETY: made by the conversion above, and not used after.
    unsafe { LocalFree(descriptor.cast()) };
    if handle as isize == -1 {
        return Err(error);
    }
    // SAFETY: a file handle just opened, owned by the File from here.
    Ok(unsafe { std::fs::File::from_raw_handle(handle) })
}

/// `start [--wait] [--window] [--dir folder] [--passthru] program [args]`: starts a program without waiting (in a
/// window of its own with --window, on Windows), as Start-Process; with --wait it runs to its end. A web address
/// or a document opens in the program the computer opens it with. --passthru outputs the process ({Id, ...}). --env
/// gives a map that is the program's whole environment.
pub fn start(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse_leading("start", call.args, &call.bare, &["w|wait", "window", "d|dir=", "passthru", "a|args=", "arg-line=", "verb=", "out=", "err=", "in=", "capture", "info=", "env=", "no-shell"])?;
    // (A ProcessStartInfo's map, given by --info or first: its FileName, ArgumentList or Arguments, WorkingDirectory
    // and redirections)
    let info = args.value("info").cloned().or_else(|| args.rest.first().filter(|v| matches!(v, Value::Map(_))).cloned());
    if let Some(info) = info {
        let field = |name: &str| info.field(name).filter(|v| !matches!(v, Value::Null));
        let Some(file) = field("FileName").map(|v| v.to_text()) else { return failed("start", "--info needs a FileName") };
        let mut words: Vec<String> = field("ArgumentList").map(|v| v.into_items().iter().map(Value::to_text).collect()).unwrap_or_default();
        if words.is_empty()
            && let Some(line) = field("Arguments")
        {
            words = command_line_words(&line.to_text());
        }
        let mut rebuilt = vec![Value::Str("--passthru".into())];
        if field("RedirectStandardOutput").is_some_and(|v| v.truthy()) || field("RedirectStandardError").is_some_and(|v| v.truthy()) {
            rebuilt.push(Value::Str("--capture".into()));
        }
        if let Some(dir) = field("WorkingDirectory").filter(|d| !d.to_text().is_empty()) {
            rebuilt.push(Value::Str("--dir".into()));
            rebuilt.push(dir);
        }
        if field("CreateNoWindow").is_none_or(|v| !v.truthy()) && field("UseShellExecute").is_some_and(|v| v.truthy()) {
            rebuilt.push(Value::Str("--window".into()));
        }
        // (Without UseShellExecute, .NET's default, only a program starts: a name that isn't one fails, and never goes
        // to the computer's opener as an address or document)
        if field("UseShellExecute").is_none_or(|v| !v.truthy()) {
            rebuilt.push(Value::Str("--no-shell".into()));
        }
        // (Its Environment, the program's whole environment, as .NET gives it)
        if let Some(env @ Value::Map(_)) = field("Environment") {
            rebuilt.push(Value::Str("--env".into()));
            rebuilt.push(env);
        }
        rebuilt.push(Value::Str("--".into()));
        rebuilt.push(Value::Str(file));
        rebuilt.extend(words.into_iter().map(Value::Str));
        let bare = vec![true; rebuilt.len()];
        return start(shell, Call { name: "start".into(), args: rebuilt, bare, input: None }, out);
    }
    let mut rest = args.rest.clone().into_iter();
    let Some(what) = rest.next().map(|v| v.to_text()) else { return failed("start", "needs a program") };
    let mut words: Vec<String> = rest.flat_map(Value::into_items).map(|v| v.to_text()).collect();
    if let Some(more) = args.value("args") {
        words.extend(more.clone().into_items().iter().map(Value::to_text));
    }
    // (Start-Process joins its arguments with spaces, and the program reads them again as a command line)
    if let Some(line) = args.value("arg-line") {
        let joined = line.clone().into_items().iter().map(Value::to_text).collect::<Vec<_>>().join(" ");
        words.extend(command_line_words(&joined));
    }
    // (-Verb RunAs: as an administrator, through sudo where there's no Windows to ask)
    let elevate = args.text("verb").is_some_and(|v| v.eq_ignore_ascii_case("runas"));
    if elevate && shell.system.os() != "windows" {
        let mut all = vec![what.clone()];
        all.append(&mut words);
        words = all;
        return start_spawned(shell, &args, "sudo".into(), words, out);
    }
    if elevate {
        // (Windows asks for an administrator through PowerShell's own Start-Process, which Windows always has)
        let command = start_process(&what, &words, true, args.has("wait"));
        return start_spawned(shell, &args, "powershell".into(), vec!["-NoProfile".into(), "-Command".into(), command], out);
    }
    start_spawned(shell, &args, what, words, out)
}

/// Windows PowerShell's Start-Process starting a program (or opening a document or web address) with its words, as
/// an administrator with `elevate`. Start-Process joins its arguments into one command line the program reads again,
/// so they're given as one, each quoted as Windows' programs read quotes; and every value is in single quotes, which
/// nothing inside can end.
pub(super) fn start_process(what: &str, words: &[String], elevate: bool, wait: bool) -> String {
    let verb = if elevate { " -Verb RunAs" } else { "" };
    let line = words.iter().map(|w| windows_arg(w)).collect::<Vec<_>>().join(" ");
    let list = if words.is_empty() { String::new() } else { format!(" -ArgumentList {}", crate::translate::ps_quoted(&line)) };
    let wait = if wait { " -Wait" } else { "" };
    format!("Start-Process{verb} -FilePath {}{list}{wait}", crate::translate::ps_quoted(what))
}

/// A word as a Windows program's command line holds it, read back whole by CommandLineToArgvW: in double quotes when
/// it has spaces or quotes (or is empty), its quotes and the backslashes before them escaped.
pub fn windows_arg(word: &str) -> String {
    if !word.is_empty() && !word.contains([' ', '\t', '\n', '"']) {
        return word.to_string();
    }
    let mut quoted = String::from('"');
    let mut slashes = 0;
    for c in word.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(slashes * 2 + 1));
                quoted.push('"');
                slashes = 0;
            }
            c => {
                quoted.push_str(&"\\".repeat(slashes));
                quoted.push(c);
                slashes = 0;
            }
        }
    }
    quoted.push_str(&"\\".repeat(slashes * 2));
    quoted.push('"');
    quoted
}

/// A command line split into its words as programs read theirs: spaces between words, double quotes around words
/// with spaces, `\"` a quote.
pub fn command_line_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut any = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'"') => {
                chars.next();
                word.push('"');
                any = true;
            }
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

fn start_spawned(shell: &mut Shell, args: &Args, what: String, words: Vec<String>, out: &mut Out) -> Res<()> {
    let path = shell.env_var("PATH").unwrap_or_default().to_string();
    let (program, words) = match shell.system.find(&what, &path, &shell.cwd) {
        Some(found) => (found, words),
        // (--no-shell, as .NET's Process.Start without UseShellExecute: only a program, failing as .NET does)
        None if args.has("no-shell") => {
            let cwd = args.text("dir").map(|d| shell.path(&d)).unwrap_or_else(|| shell.cwd.clone());
            return failed("start", format!("An error occurred trying to start process '{what}' with working directory '{}'. No such file or directory", crate::value::path_text(&cwd)));
        }
        None => {
            // (Not a program: a web address or document, opened as the computer opens it. On Windows through
            // PowerShell's Start-Process, never cmd's start, which would read & | < > in an address as commands)
            if shell.system.os() == "windows" {
                let command = start_process(&what, &words, false, false);
                (program(shell, "powershell", "start")?, vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), command])
            } else {
                let opener = if shell.system.os() == "macos" { "open" } else { "xdg-open" };
                let program = program(shell, opener, "start")?;
                let mut all = vec![what.clone()];
                all.extend(words);
                (program, all)
            }
        }
    };
    let cwd = args.text("dir").map(|d| shell.path(&d)).unwrap_or_else(|| shell.cwd.clone());
    let mut spawn = Spawn { cwd, ..shell.spawn(program.clone(), words) };
    if let Some(Value::Map(env)) = args.value("env") {
        spawn.env = env.borrow().keys().filter_map(|k| env.borrow().get(k).filter(|v| !matches!(v, Value::Null)).map(|v| (k.clone(), v.to_text()))).collect();
    }
    let name = crate::value::path_text(std::path::Path::new(&program));
    let name = name.rsplit(['/', '\\']).next().unwrap_or(&name).trim_end_matches(".exe").to_string();
    // (Output and errors to files, and input from one, as -RedirectStandardOutput and the like: the program then runs
    // to its end here)
    let file_out = |key: &str| -> Res<Option<std::fs::File>> {
        match args.text(key) {
            Some(path) => std::fs::File::create(shell.path(&path)).map(Some).map_err(|e| Flow::Fail(format!("start: {path}: {e}"))),
            None => Ok(None),
        }
    };
    let (stdout, stderr) = (file_out("out")?, file_out("err")?);
    let stdin = match args.text("in") {
        Some(path) => Some(std::fs::File::open(shell.path(&path)).map_err(|e| Flow::Fail(format!("start: {path}: {e}")))?),
        None => None,
    };
    if args.has("wait") {
        let stdout = stdout.map(Output::File).unwrap_or(Output::Inherit);
        let stderr = stderr.map(Output::File).unwrap_or(Output::Inherit);
        let stdin = stdin.map(Input::File).unwrap_or(Input::Null);
        let code = shell.system.run(&spawn, stdin, stdout, stderr).map_err(|e| Flow::Fail(format!("start: {e}")))?;
        if args.has("passthru") {
            let mut map = Map::new();
            map.insert("ProcessName", Value::Str(name));
            map.insert("ExitCode", Value::Int(i64::from(code)));
            map.insert("HasExited", Value::Bool(true));
            shell.emit(out, Value::map(map));
        }
        return Ok(());
    }
    let io = crate::system::StartIo { capture: args.has("capture"), input: stdin, out: stdout, err: stderr };
    let running = shell.system.start(&spawn, args.has("window"), io).map_err(|e| Flow::Fail(format!("start: {what}: {e}")))?;
    let id = running.id();
    shell.running.insert(id, running);
    if args.has("passthru") {
        let mut map = Map::new();
        map.insert("Id", Value::Int(i64::from(id)));
        map.insert("ProcessName", Value::Str(name));
        shell.emit(out, Value::map(map));
    }
    Ok(())
}

/// The id of a process given as a number or a process (a map with its Id).
fn id_of(value: &Value) -> Option<u32> {
    match value {
        Value::Map(_) => value.field("Id").and_then(|v| v.as_int()),
        other => other.as_int(),
    }
    .and_then(|n| u32::try_from(n).ok())
}

/// `proc-exit process`: a started program's exit code once it has ended (null while it runs), as .NET's ExitCode.
pub fn proc_exit(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let Some(value) = call.args.first() else { return failed("proc-exit", "needs a process") };
    let code = match id_of(value).and_then(|id| shell.running.get_mut(&id)) {
        Some(running) => running.try_wait().map_err(|e| Flow::Fail(format!("proc-exit: {e}")))?.map(|c| Value::Int(i64::from(c))).unwrap_or(Value::Null),
        None => value.field("ExitCode").unwrap_or(Value::Null),
    };
    shell.emit(out, code);
    Ok(())
}

/// `proc-exited process`: whether a process has ended, as .NET's HasExited.
pub fn proc_exited(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let Some(value) = call.args.first() else { return failed("proc-exited", "needs a process") };
    let id = id_of(value);
    let ended = match id.and_then(|id| shell.running.get_mut(&id)) {
        Some(running) => running.try_wait().map_err(|e| Flow::Fail(format!("proc-exited: {e}")))?.is_some(),
        None => match id {
            Some(id) => !shell.system.processes().map_err(|e| Flow::Fail(format!("proc-exited: {e}")))?.iter().any(|p| p.id == id),
            None => value.field("HasExited").is_some_and(|v| v.truthy()),
        },
    };
    shell.emit(out, Value::Bool(ended));
    Ok(())
}

/// `proc-output [--errors] process`: what a program started with `start --capture` wrote, once it has ended, as
/// .NET's StandardOutput.ReadToEnd().
pub fn proc_output(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("proc-output", call.args, &call.bare, &["errors"])?;
    let Some(value) = args.rest.first() else { return failed("proc-output", "needs a process") };
    let Some(running) = id_of(value).and_then(|id| shell.running.get_mut(&id)) else {
        return failed("proc-output", "needs a process start --capture started");
    };
    let text = running.output(args.has("errors"));
    shell.emit(out, Value::Str(text));
    Ok(())
}

/// `task-result value`: a task's result: a started program's output (from .ReadToEndAsync()) once it has ended,
/// or a value's own Result.
pub fn task_result(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let Some(value) = call.args.first() else { return failed("task-result", "needs a task") };
    if let (Some(Value::Str(task)), Some(process)) = (value.field("Task"), value.field("Process")) {
        let Some(running) = id_of(&process).and_then(|id| shell.running.get_mut(&id)) else {
            return failed("task-result", "the process isn't one start --capture started");
        };
        let _ = running.wait();
        let text = running.output(task == "errors");
        shell.emit(out, Value::Str(text));
        return Ok(());
    }
    shell.emit(out, value.field("Result").unwrap_or(Value::Null));
    Ok(())
}

/// `proc-affinity [--set mask] process`: the processors a process may run on, as a mask (.NET's
/// ProcessorAffinity), or keeps it to the mask's.
pub fn proc_affinity(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("proc-affinity", call.args, &call.bare, &["set="])?;
    let id = args.rest.first().and_then(id_of).unwrap_or_else(|| shell.system.pid());
    match args.number("proc-affinity", "set")? {
        Some(mask) => shell.system.set_affinity(id, mask as u64).map_err(|e| Flow::Fail(format!("proc-affinity: {e}"))),
        None => {
            let mask = shell.system.affinity(id).map_err(|e| Flow::Fail(format!("proc-affinity: {e}")))?;
            shell.emit(out, Value::Int(mask as i64));
            Ok(())
        }
    }
}

/// `ports [--port n]`: the TCP ports listened on, as Get-NetTCPConnection -State Listen: LocalAddress, LocalPort,
/// State and OwningProcess.
pub fn ports(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("ports", call.args, &call.bare, &["p|port="])?;
    let port = args.number("ports", "port")?;
    let listeners = shell.system.listeners().map_err(|e| Flow::Fail(format!("ports: {e}")))?;
    for listener in listeners {
        if port.is_some_and(|p| p != i64::from(listener.port)) {
            continue;
        }
        let mut map = Map::new();
        map.insert("LocalAddress", Value::Str(listener.address));
        map.insert("LocalPort", Value::Int(i64::from(listener.port)));
        map.insert("State", Value::Str("Listen".into()));
        map.insert("OwningProcess", Value::Int(i64::from(listener.pid)));
        shell.emit(out, Value::map(map));
    }
    Ok(())
}

/// `ip-addresses`: the computer's network addresses: Address, AddressFamily (InterNetwork or InterNetworkV6, as
/// .NET names them), Interface, Loopback and Up.
pub fn ip_addresses(shell: &mut Shell, _call: Call, out: &mut Out) -> Res<()> {
    let addresses = shell.system.addresses().map_err(|e| Flow::Fail(format!("ip-addresses: {e}")))?;
    for address in addresses {
        let mut map = Map::new();
        map.insert("Address", Value::Str(address.address));
        map.insert("AddressFamily", Value::Str(if address.v6 { "InterNetworkV6" } else { "InterNetwork" }.into()));
        map.insert("Interface", Value::Str(address.interface));
        map.insert("Loopback", Value::Bool(address.loopback));
        map.insert("Up", Value::Bool(address.up));
        shell.emit(out, Value::map(map));
    }
    Ok(())
}

/// `net-interfaces`: the network interfaces, as .NET's NetworkInterface gives them: Name, OperationalStatus (Up or
/// Down), NetworkInterfaceType (Loopback or Ethernet) and UnicastAddresses, each with its Address (AddressFamily
/// InterNetwork or InterNetworkV6, and the address as its text).
pub fn net_interfaces(shell: &mut Shell, _call: Call, out: &mut Out) -> Res<()> {
    let addresses = shell.system.addresses().map_err(|e| Flow::Fail(format!("net-interfaces: {e}")))?;
    let mut names: Vec<String> = Vec::new();
    for a in &addresses {
        if !names.contains(&a.interface) {
            names.push(a.interface.clone());
        }
    }
    for name in names {
        let mine: Vec<_> = addresses.iter().filter(|a| a.interface == name).collect();
        let mut map = Map::new();
        map.insert("Name", Value::Str(name.clone()));
        map.insert("OperationalStatus", Value::Str(if mine.iter().any(|a| a.up) { "Up" } else { "Down" }.into()));
        map.insert("NetworkInterfaceType", Value::Str(if mine.iter().all(|a| a.loopback) { "Loopback" } else { "Ethernet" }.into()));
        let unicast = mine
            .iter()
            .map(|a| {
                let mut address = Map::new();
                address.insert("AddressFamily", Value::Str(if a.v6 { "InterNetworkV6" } else { "InterNetwork" }.into()));
                address.insert("IPAddressToString", Value::Str(a.address.clone()));
                address.insert("ToString", Value::Str(a.address.clone()));
                let mut entry = Map::new();
                entry.insert("Address", Value::map(address));
                Value::map(entry)
            })
            .collect();
        map.insert("UnicastAddresses", Value::list(unicast));
        shell.emit(out, Value::map(map));
    }
    Ok(())
}

/// `free-port`: a TCP port nothing on this computer listens on, as a TcpListener on port 0 is given.
pub fn free_port(shell: &mut Shell, _call: Call, out: &mut Out) -> Res<()> {
    let port = shell.system.free_port().map_err(|e| Flow::Fail(format!("free-port: {e}")))?;
    shell.emit(out, Value::Int(i64::from(port)));
    Ok(())
}

/// `title-case [text]`: each word's first letter a capital and the rest small, words all in capitals kept, as
/// .NET's TextInfo.ToTitleCase.
pub fn title_case(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in subjects(call.input, call.args) {
        let text = value.to_text();
        let mut result = String::new();
        for (i, word) in text.split(' ').enumerate() {
            if i > 0 {
                result.push(' ');
            }
            let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
            if !letters.is_empty() && letters.iter().all(|c| c.is_uppercase()) {
                result.push_str(word);
                continue;
            }
            let mut first = true;
            for c in word.chars() {
                if first && c.is_alphabetic() {
                    result.extend(c.to_uppercase());
                    first = false;
                } else {
                    result.extend(c.to_lowercase());
                }
            }
        }
        shell.emit(out, Value::Str(result));
    }
    Ok(())
}

/// The clipboard's programs for this computer, to write (and read) it.
fn clipboard_programs(shell: &Shell, read: bool) -> Vec<(&'static str, Vec<&'static str>)> {
    match shell.system.os() {
        "windows" if read => vec![],
        "windows" => vec![("clip", vec![])],
        "macos" if read => vec![("pbpaste", vec![])],
        "macos" => vec![("pbcopy", vec![])],
        _ => {
            let wayland = shell.env_var("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
            let mut programs = Vec::new();
            if wayland {
                programs.push(if read { ("wl-paste", vec!["-n"]) } else { ("wl-copy", vec![]) });
            }
            programs.push(if read { ("xclip", vec!["-o", "-selection", "clipboard"]) } else { ("xclip", vec!["-selection", "clipboard"]) });
            programs.push(if read { ("xsel", vec!["--clipboard", "--output"]) } else { ("xsel", vec!["--clipboard", "--input"]) });
            programs
        }
    }
}

/// `clip [--get] [values]`: puts text on the clipboard (the values, or the input's lines), as Set-Clipboard; with
/// --get, the clipboard's text, as Get-Clipboard.
pub fn clip(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("clip", call.args, &call.bare, &["g|get", "a|append"])?;
    let path = shell.env_var("PATH").unwrap_or_default().to_string();
    let read = args.has("get");
    let found = clipboard_programs(shell, read).into_iter().find_map(|(name, words)| shell.system.find(name, &path, &shell.cwd).map(|p| (p, words)));
    let Some((program, words)) = found else {
        return failed("clip", "this computer has no clipboard program (wl-clipboard, xclip or xsel on Linux)");
    };
    let words: Vec<String> = words.into_iter().map(String::from).collect();
    if read {
        let (code, text, err) = captured(shell, program, words, None)?;
        if code != 0 {
            return failed("clip", err.trim());
        }
        for line in text.lines() {
            shell.emit(out, Value::Str(line.to_string()));
        }
        return Ok(());
    }
    let values = subjects(call.input, args.rest.clone());
    let mut text = values.iter().map(Value::to_text).collect::<Vec<_>>().join("\n");
    if args.has("append") {
        let (_, before, _) = clipboard_programs(shell, true)
            .into_iter()
            .find_map(|(name, words)| shell.system.find(name, &path, &shell.cwd).map(|p| (p, words)))
            .map(|(p, w)| captured(shell, p, w.into_iter().map(String::from).collect(), None))
            .transpose()?
            .unwrap_or_default();
        // (On a line after what the clipboard had, as Set-Clipboard -Append puts it)
        if !before.is_empty() {
            text = format!("{}\n{text}", before.strip_suffix('\n').unwrap_or(&before));
        }
    }
    let (code, _, err) = captured(shell, program, words, Some(text.into_bytes()))?;
    if code != 0 {
        return failed("clip", err.trim());
    }
    Ok(())
}

/// `fetch [-o file] [-X method] [-H 'Name: value' ...] [-d body] [--json] [--full] url`: a web request through curl
/// (which Windows, macOS and Linux have), as Invoke-WebRequest and Invoke-RestMethod: the response's text (read
/// from JSON with --json; {StatusCode, Content, Headers} with --full), or saved to a file with -o. A status of 400
/// or more fails, unless --skip-http-error-check; --max-redirects limits the redirects followed.
/// Why a request failed, as .NET's HttpClient says it: a name that can't be found and a connection refused with
/// their host and port, else curl's own reason.
fn request_failure(url: &str, code: i32, err: &str, windows: bool) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => (h.to_string(), p.to_string()),
        _ => (authority.to_string(), if url.starts_with("http://") { "80".into() } else { "443".into() }),
    };
    match code {
        6 if windows => format!("No such host is known. ({host}:{port})"),
        6 => format!("Name or service not known ({host}:{port})"),
        7 if windows => format!("No connection could be made because the target machine actively refused it. ({host}:{port})"),
        7 => format!("Connection refused ({host}:{port})"),
        28 => "The request was canceled due to the configured HttpClient.Timeout of 100 seconds elapsing.".into(),
        _ => err.trim().trim_start_matches("curl: ").to_string(),
    }
}

/// An HTTP status's reason phrase, as .NET names it.
fn reason_phrase(status: u16) -> &'static str {
    match status {
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

pub fn fetch(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse(
        "fetch",
        call.args,
        &call.bare,
        &["o|out|outfile=", "X|method=", "H|header|headers=*", "d|data|body=", "json", "rest", "full", "content-type=", "user-agent=", "timeout=", "params=", "skip-http-error-check", "max-redirects="],
    )?;
    // (A map of Invoke-RestMethod's parameters, splatted: each is the flag of its name)
    if let Some(params) = args.value("params").cloned() {
        let mut words: Vec<Value> = Vec::new();
        for flag in ["json", "rest", "full", "skip-http-error-check"] {
            if args.has(flag) {
                words.push(Value::Str(format!("--{flag}")));
            }
        }
        let mut url = None;
        if let Value::Map(map) = params {
            for (key, value) in crate::value::owned(map).0 {
                let flag = match key.to_lowercase().as_str() {
                    "uri" => {
                        url = Some(value);
                        continue;
                    }
                    "method" => "--method",
                    "headers" => "--header",
                    "body" => "--data",
                    "contenttype" => "--content-type",
                    "useragent" => "--user-agent",
                    "timeoutsec" => "--timeout",
                    "outfile" => "--out",
                    "maximumredirection" => "--max-redirects",
                    "skiphttperrorcheck" => {
                        if value.truthy() {
                            words.push(Value::Str("--skip-http-error-check".into()));
                        }
                        continue;
                    }
                    "usebasicparsing" | "erroraction" => continue,
                    other => return failed("fetch", format!("no parameter {other} it knows")),
                };
                words.push(Value::Str(flag.into()));
                words.push(value);
            }
        }
        let Some(url) = url else { return failed("fetch", "the parameters need a Uri") };
        words.push(url);
        let bare = words.iter().map(|w| matches!(w, Value::Str(s) if s.starts_with("--"))).collect();
        return fetch(shell, Call { name: "fetch".into(), args: words, bare, input: call.input }, out);
    }
    let Some(url) = args.rest.first().map(Value::to_text) else { return failed("fetch", "needs a web address") };
    let curl = program(shell, "curl", "fetch")?;
    let mut words: Vec<String> = vec!["-sSL".into(), "-D".into(), "-".into()];
    if let Some(method) = args.text("method") {
        words.extend(["-X".into(), method.to_uppercase()]);
    }
    // (The headers and the address go in curl's config file, not on its command line: see CurlConfig)
    let mut options: Vec<(&str, String)> = Vec::new();
    if let Some(headers) = args.value("header") {
        // (Each -H a line or a map of them, as Invoke-RestMethod's -Headers)
        let given = if let Value::Map(_) = headers { vec![headers.clone()] } else { headers.clone().into_items() };
        for h in given {
            match h {
                Value::Map(map) => {
                    for (k, v) in &map.borrow().0 {
                        options.push(("header", format!("{k}: {}", v.to_text())));
                    }
                }
                other => options.push(("header", other.to_text())),
            }
        }
    }
    // (curl reads a header starting with @ as a file of headers to send, which would send a file of this computer's)
    if let Some((_, at)) = options.iter().find(|(_, h)| h.starts_with('@')) {
        return failed("fetch", format!("'{at}' isn't a header (Name: value)"));
    }
    if let Some(kind) = args.text("content-type") {
        options.push(("header", format!("Content-Type: {kind}")));
    }
    if let Some(agent) = args.text("user-agent") {
        words.extend(["-A".into(), agent]);
    }
    if let Some(seconds) = args.text("timeout") {
        words.extend(["--max-time".into(), seconds]);
    }
    // (Invoke-WebRequest's -MaximumRedirection: past it, the request fails)
    if let Some(most) = args.number("fetch", "max-redirects")? {
        words.extend(["--max-redirs".into(), most.max(0).to_string()]);
    }
    let body = args.value("data").map(|b| match b {
        Value::Map(_) | Value::List(_) => crate::json::write(b, false),
        other => other.to_text(),
    });
    if body.is_some() {
        words.extend(["--data-binary".into(), "@-".into()]);
    }
    let file = args.text("out").map(|f| shell.path(&f));
    if let Some(file) = &file {
        words.extend(["-o".into(), crate::value::path_text(file)]);
    }
    // (Given as url's value, so an address starting with - is never read as one of curl's options)
    options.push(("url", url.clone()));
    let config = CurlConfig::new("fetch", &options)?;
    words.extend(config.words());
    let (code, text, err) = captured(shell, curl, words, body.map(String::into_bytes))?;
    drop(config);
    if code != 0 {
        // (In a translated script a request that fails stops it where a catch takes it, with .NET's reason, as
        // Invoke-WebRequest's and Invoke-RestMethod's errors do: 2026-12-11, a script's catch for a site it couldn't
        // reach never ran)
        if crate::value::powershell_text() {
            return Err(Flow::Error(request_failure(&url, code, &err, shell.system.os() == "windows")));
        }
        return failed("fetch", format!("{url}: {}", err.trim()));
    }
    // (curl's -D - writes each response's headers first: the last block before the body is the final one's)
    let (status, headers, content) = split_response(&text);
    // (-SkipHttpErrorCheck: an error's answer is given as any other is)
    if status >= 400 && !args.has("skip-http-error-check") {
        shell.error_status = Some(i64::from(status));
        if crate::value::powershell_text() {
            return Err(Flow::Error(format!("Response status code does not indicate success: {status} ({}).", reason_phrase(status))));
        }
        return failed("fetch", format!("{url}: the server answered {status}{}", if content.trim().is_empty() { String::new() } else { format!(": {}", content.trim()) }));
    }
    if file.is_some() {
        return Ok(());
    }
    // (--rest reads JSON when the server says it's JSON or it looks like it, else gives the text, as Invoke-RestMethod)
    let looks_json = headers.get_loose("content-type").is_some_and(|t| t.to_text().contains("json")) || content.trim_start().starts_with(['{', '[']);
    let value = if args.has("json") || (args.has("rest") && looks_json) {
        crate::json::read(&content).map_err(|e| Flow::Fail(format!("fetch: {url} didn't answer with JSON: {e}")))?
    } else {
        Value::Str(content)
    };
    if args.has("full") {
        let mut map = Map::new();
        map.insert("StatusCode", Value::Int(i64::from(status)));
        map.insert("Content", value);
        map.insert("Headers", Value::map(headers));
        shell.emit(out, Value::map(map));
    } else {
        shell.emit(out, value);
    }
    Ok(())
}

/// curl's output with -D -: header blocks (one per redirect), then the body. The last block's status and headers,
/// and the body.
fn split_response(text: &str) -> (u16, Map, String) {
    let mut rest = text;
    let mut status = 0;
    let mut headers = Map::new();
    while rest.starts_with("HTTP/") {
        let end = rest.find("\r\n\r\n").map(|e| (e, 4)).or_else(|| rest.find("\n\n").map(|e| (e, 2)));
        let Some((at, skip)) = end else { break };
        let block = &rest[..at];
        headers = Map::new();
        for (i, line) in block.lines().enumerate() {
            if i == 0 {
                status = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
            } else if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim(), Value::Str(v.trim().to_string()));
            }
        }
        rest = &rest[at + skip..];
    }
    (status, headers, rest.to_string())
}

/// `read-line [--secret] [prompt]`: a line typed in, as Read-Host (not shown as typed with --secret).
pub fn read_line(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("read-line", call.args, &call.bare, &["s|secret|assecurestring"])?;
    if crate::shell::non_interactive() {
        return Err(Flow::Error("PowerShell is in NonInteractive mode. Read and Prompt functionality is not available.".into()));
    }
    if let Some(prompt) = args.rest.first() {
        shell.write_out(&format!("{}: ", prompt.to_text()));
    }
    let raw = if args.has("secret") { crate::term::no_echo() } else { None };
    let mut line = String::new();
    if shell.stdin {
        let _ = std::io::stdin().read_line(&mut line);
    }
    drop(raw);
    if args.has("secret") {
        shell.write_out("\n");
    }
    shell.emit(out, Value::Str(line.trim_end_matches(['\r', '\n']).to_string()));
    Ok(())
}

/// `tempfile [--ext .txt]`: makes an empty file of its own in the temporary folder, giving its path, as
/// [IO.Path]::GetTempFileName().
pub fn tempfile(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("tempfile", call.args, &call.bare, &["e|ext="])?;
    let dir = std::path::PathBuf::from(shell.temp_folder());
    let ext = args.text("ext").unwrap_or_else(|| ".tmp".into());
    for _ in 0..100 {
        let name = format!("tmp{:08x}{ext}", super::data::next_random() as u32);
        let path = dir.join(name);
        // (This user's alone, as GetTempFileName's is, so what's kept in it isn't open to others)
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&path) {
            Ok(_) => {
                shell.emit(out, Value::Str(crate::value::path_text(&path)));
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return failed("tempfile", format!("{}: {e}", dir.display())),
        }
    }
    failed("tempfile", "couldn't make a file of its own")
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;
