//! The shell itself: env, which, run, source, set, sleep, date, help and history.

use super::{Args, Call, failed, path_of};
use crate::shell::{Flow, Out, Res, Shell};
use crate::value::{Map, Value};
use std::time::Duration;

pub fn env(shell: &mut Shell, _call: Call, out: &mut Out) -> Res<()> {
    let mut lines: Vec<String> = shell.env().iter().map(|(k, v)| format!("{k}={v}")).collect();
    lines.sort();
    for line in lines {
        shell.emit(out, Value::Str(line));
    }
    Ok(())
}

/// `which [--info] [--program] names`: where each program is, or the name of a built-in command or function. With
/// --info each is an object as PowerShell's Get-Command gives ({Name, CommandType, Source, Path, Definition}), and with
/// --program only programs are looked for, as -CommandType Application does.
pub fn which(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("which", call.args, &call.bare, &["info", "program"])?;
    if args.rest.is_empty() {
        return failed("which", "needs a name");
    }
    let (info, programs_only) = (args.has("info"), args.has("program"));
    let path = shell.env_var("PATH").unwrap_or_default().to_string();
    let mut missing = Vec::new();
    for value in args.rest.clone() {
        let name = value.to_text();
        if !programs_only {
            let kind = if shell.function(&name).is_some() {
                Some("Function")
            } else if super::find(&name).is_some() || (shell.system.find(&name, &path, &shell.cwd).is_none() && shell.autoload(&name)) {
                Some("Cmdlet")
            } else {
                None
            };
            if let Some(kind) = kind {
                let found = if info { command_info(name.clone(), kind, String::new()) } else { Value::Str(name) };
                shell.emit(out, found);
                continue;
            }
        }
        // (A script named without its .ps1 is found, as it runs)
        let script = || shell.ps1_named(&name, &path).filter(|_| !programs_only && crate::value::powershell_text());
        match shell.system.find(&name, &path, &shell.cwd).or_else(|| script().map(|script| crate::value::path_text(&script))) {
            Some(found) if info => {
                let file = found.rsplit(['/', '\\']).next().unwrap_or(&found).to_string();
                let kind = if found.to_lowercase().ends_with(".ps1") { "ExternalScript" } else { "Application" };
                shell.emit(out, command_info(file, kind, found));
            }
            Some(found) => shell.emit(out, Value::Str(found)),
            None => missing.push(name),
        }
    }
    if !missing.is_empty() {
        shell.status = 1;
    }
    Ok(())
}

/// A command as PowerShell's Get-Command gives it: a program's Source, Path and Definition are its file.
fn command_info(name: String, kind: &str, file: String) -> Value {
    let mut map = Map::new();
    map.insert("Name", Value::Str(name));
    map.insert("CommandType", Value::Str(kind.into()));
    map.insert("Source", Value::Str(file.clone()));
    map.insert("Path", if file.is_empty() { Value::Null } else { Value::Str(file.clone()) });
    map.insert("Definition", Value::Str(file));
    Value::map(map)
}

pub fn run(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = call.args.into_iter();
    let bare: Vec<bool> = call.bare.into_iter().skip(1).collect();
    match args.next() {
        Some(Value::Block(block)) => {
            // (With nothing piped to it, the block sees the $it it's run in, as `& { $_ }` in ForEach-Object sees
            // the item)
            let input = call.input.map(Value::list).unwrap_or_else(|| shell.get_var("it"));
            shell.run_block_with_it(&block, input, out)
        }
        Some(Value::File(file)) => shell.run_named(&crate::value::path_text(&file.path), args.collect(), bare, call.input, out),
        Some(name) => shell.run_named(&name.to_text(), args.collect(), bare, call.input, out),
        None => failed("run", "needs what to run"),
    }
}

/// Runs a script as `pwsh -File` runs it, a process of its own: an error that ends it doesn't end what ran it.
pub fn run_own(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    match run(shell, call, out) {
        Err(Flow::Error(message) | Flow::Fail(message)) => {
            shell.ended_apart(message, out);
            Ok(())
        }
        other => other,
    }
}

pub fn source(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = call.args.into_iter();
    let Some(value) = args.next() else { return failed("source", "needs a file") };
    // (A block, as `. $block` and `. ([scriptblock]::Create($text))` give one, runs here, its variables kept)
    if let Value::Block(block) = &value {
        return shell.run_block(block, out);
    }
    let path = path_of(shell, &value)?;
    let args: Vec<Value> = args.collect();
    // (A translated script's `. name` finds a command as PowerShell does: a function, a script on the PATH, either
    // without its .ps1)
    if crate::value::powershell_text() && matches!(value, Value::Str(_)) {
        let bare = call.bare.into_iter().skip(1).collect();
        return shell.dot_source(&value.to_text(), &path, args, bare, call.input, out);
    }
    let args = crate::shell::plain_words(args, Vec::new()).0;
    shell.source_file(&path, args.into_iter().flat_map(Value::into_items).collect(), out)
}

pub fn set(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    if call.args.is_empty() {
        for name in shell.variable_names() {
            let value = shell.get_var(&name);
            let mut lines = Vec::new();
            value.display_lines(&mut lines);
            shell.emit(out, Value::Str(format!("{name} = {}", lines.join(", "))));
        }
        return Ok(());
    }
    for value in call.args {
        match value.to_text().as_str() {
            "-e" | "errexit" => shell.options.errexit = true,
            "+e" | "+errexit" => shell.options.errexit = false,
            "stop-on-error" => shell.options.stop_on_error = true,
            "+stop-on-error" => shell.options.stop_on_error = false,
            // (PowerShell's $PSStyle.OutputRendering: tables' headers in color, or plain)
            "ps-colors" => shell.ps_format.plain = false,
            "+ps-colors" => shell.ps_format.plain = true,
            other => return failed("set", format!("no option '{other}': -e, +e, stop-on-error, +stop-on-error, ps-colors or +ps-colors")),
        }
    }
    Ok(())
}

pub fn sleep(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let Some(seconds) = call.args.first().and_then(|v| v.as_number()).map(|n| n.as_f64()) else {
        return failed("sleep", "needs how many seconds");
    };
    // (By the computer's clock, so a played one's waits take no time. `as` keeps a wait too long to count, which
    // Duration::from_secs_f64 panicked at, at the longest)
    let end = shell.system.now_ms().saturating_add((seconds.max(0.0) * 1000.0) as i64);
    // (In steps, so Ctrl+C stops it)
    loop {
        shell.check_interrupt()?;
        let left = end.saturating_sub(shell.system.now_ms());
        if left <= 0 {
            return Ok(());
        }
        shell.system.sleep(Duration::from_millis(left.min(50) as u64));
    }
}

/// A time as text by a strftime-like format: %Y %m %d %H %M %S %s and %%.
/// `splat value`: a map's entries as `-name value` words (true as `-name` alone, false left out), or a list's items,
/// as PowerShell's `@name` gives a command its arguments: given to a command, each is an argument of its own.
pub fn splat(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    use crate::value::Given;
    let powershell = crate::value::powershell_text();
    // (The names the $args here was given: what a script makes of it, such as `$args | where`, still has them, as
    // PowerShell's marked strings do)
    let names_of = |value: &Value| match value {
        Value::List(items) => items.borrow().names.clone(),
        _ => None,
    };
    let here = if powershell { names_of(&shell.get_var("args")) } else { None };
    let mut words = Vec::new();
    for value in call.args {
        match value {
            Value::Map(map) if powershell => words.extend(crate::value::owned(map).0.into_iter().map(|(key, value)| Given::Pair(key, value).value())),
            Value::Map(map) => words.extend(crate::value::owned(map).0.into_iter().flat_map(|(key, value)| Given::Pair(key, value).words()).map(|(word, _)| word)),
            other if !powershell => words.extend(other.into_items()),
            other => {
                let own = names_of(&other);
                // (In PowerShell only what was written as a parameter's name is one: '-c' in an array is a value)
                let is_name = |text: &str| [&own, &here].into_iter().flatten().any(|names| names.iter().any(|n| n == text));
                let mut items = other.into_items().into_iter();
                while let Some(item) = items.next() {
                    words.push(match item {
                        Value::Str(text) if is_name(&text) => {
                            let value = if text.ends_with(':') { items.next() } else { None };
                            Given::Word(text, value).value()
                        }
                        other => other,
                    });
                }
            }
        }
    }
    // (Kept as a splat, so a command given it takes its words as arguments of their own)
    let mut map = crate::value::Map(Vec::new(), crate::value::MapKind::Splat);
    map.insert("Splat", Value::list(words));
    shell.emit(out, Value::map(map));
    Ok(())
}

/// `transcript start [-a] file`, `transcript stop`: keeps what the shell writes in a file, as Start-Transcript and
/// Stop-Transcript (-a adds to the file).
pub fn transcript(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = super::Args::parse("transcript", call.args, &call.bare, &["a|append"])?;
    match args.rest.first().map(Value::to_text).as_deref() {
        Some("start") => {
            let Some(file) = args.rest.get(1) else { return failed("transcript", "start needs a file") };
            let path = path_of(shell, file)?;
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let opened = std::fs::OpenOptions::new().create(true).write(true).append(args.has("append")).truncate(!args.has("append")).open(&path);
            match opened {
                Ok(f) => {
                    shell.transcript = Some(f);
                    // (Its output, as Start-Transcript's, so `| ignore` keeps it quiet)
                    shell.emit(out, Value::Str(format!("Transcript started, output file is {}", crate::value::path_text(&path))));
                    Ok(())
                }
                Err(e) => failed("transcript", format!("{}: {e}", path.display())),
            }
        }
        Some("stop") => {
            if shell.transcript.take().is_none() {
                return failed("transcript", "no transcript has been started");
            }
            Ok(())
        }
        _ => failed("transcript", "needs start or stop"),
    }
}

/// `is-admin`: whether this runs as an administrator (root, or Windows' Administrators with their rights given).
pub fn is_admin(shell: &mut Shell, _call: Call, out: &mut Out) -> Res<()> {
    let admin = if shell.system.os() == "windows" {
        // (net session works only for an administrator)
        program_output(shell, "net", &["session"])?.is_some_and(|(code, _)| code == 0)
    } else {
        program_output(shell, "id", &["-u"])?.is_some_and(|(_, text)| text.trim() == "0")
    };
    shell.emit(out, Value::Bool(admin));
    Ok(())
}

/// `with-stop {block}`: runs the block stopping at its first failing command (a catch takes it), as a cmdlet's
/// -ErrorAction Stop does.
pub fn with_stop(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let Some(Value::Block(block)) = call.args.first() else { return failed("with-stop", "needs a block") };
    let block = block.clone();
    let options = shell.options;
    shell.options.stop_on_error = true;
    let result = shell.run_block(&block, out);
    shell.options = options;
    result
}

/// `error message`: fails with the message (stopping the script under `set stop-on-error`), as Write-Error does.
pub fn error(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let text = call.args.iter().map(Value::to_text).collect::<Vec<_>>().join(" ");
    let _ = shell;
    Err(Flow::Fail(format!("error: {text}")))
}

/// `cpu-count`: how many processors the computer has, as [Environment]::ProcessorCount.
pub fn cpu_count(shell: &mut Shell, _call: Call, out: &mut Out) -> Res<()> {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    shell.emit(out, Value::Int(n as i64));
    Ok(())
}

/// `host-name`: the computer's name, as [Environment]::MachineName.
pub fn host_name(shell: &mut Shell, _call: Call, out: &mut Out) -> Res<()> {
    let from_env = ["COMPUTERNAME", "HOSTNAME"].iter().find_map(|n| shell.env_var(n).filter(|v| !v.is_empty()).map(String::from));
    let name = from_env.or_else(|| shell.system.host_name());
    let name = match name {
        Some(name) => name,
        None => {
            let path = shell.env_var("PATH").unwrap_or_default().to_string();
            let Some(program) = shell.system.find("hostname", &path, &shell.cwd) else { return failed("host-name", "can't find the computer's name") };
            let text = crate::system::Captured::default();
            let spawn = shell.spawn(program, Vec::new());
            let writer = crate::system::Output::Shared(crate::system::SharedWriter::new(text.clone()));
            shell.system.run(&spawn, crate::system::Input::Null, writer, crate::system::Output::Null).map_err(|e| Flow::Fail(format!("host-name: {e}")))?;
            text.text().trim().to_string()
        }
    };
    shell.emit(out, Value::Str(name.split('.').next().unwrap_or(&name).to_string()));
    Ok(())
}

/// Runs a program to its end, giving its exit code and output.
fn program_output(shell: &Shell, name: &str, args: &[&str]) -> Res<Option<(i32, String)>> {
    let path = shell.env_var("PATH").unwrap_or_default().to_string();
    let Some(program) = shell.system.find(name, &path, &shell.cwd) else { return Ok(None) };
    let text = crate::system::Captured::default();
    let spawn = shell.spawn(program, args.iter().map(|a| a.to_string()).collect());
    let writer = crate::system::Output::Shared(crate::system::SharedWriter::new(text.clone()));
    let code = shell.system.run(&spawn, crate::system::Input::Null, writer, crate::system::Output::Null).map_err(|e| Flow::Fail(format!("{name}: {e}")))?;
    Ok(Some((code, text.text())))
}

/// `env-var [--set] [--remove] [--target Process|User|Machine] name [value]`: an environment variable of this
/// process, or the user's or computer's kept ones (Windows keeps them; other computers have none), as
/// [Environment]::GetEnvironmentVariable and SetEnvironmentVariable. Setting null or nothing removes one; --remove
/// removes this process's, and fails for one that isn't there, as Remove-Item Env:NAME does.
pub fn env_var(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = super::Args::parse("env-var", call.args, &call.bare, &["set", "remove", "t|target="])?;
    let Some(name) = args.rest.first().map(Value::to_text) else { return failed("env-var", "needs a variable's name") };
    if args.has("remove") {
        if shell.env_var(&name).is_none() {
            let separator = if shell.system.os() == "windows" { '\\' } else { '/' };
            return Err(Flow::Fail(format!("Cannot find path 'Env:{separator}{name}' because it does not exist.")));
        }
        shell.remove_env(&name);
        return Ok(());
    }
    let target = args.text("target").unwrap_or_else(|| "process".into()).to_lowercase();
    let key = match target.as_str() {
        "process" => None,
        "user" => Some("HKCU\\Environment"),
        "machine" => Some("HKLM\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment"),
        other => return failed("env-var", format!("no target '{other}' (Process, User or Machine)")),
    };
    if args.has("set") {
        let value = args.rest.get(1).filter(|v| !matches!(v, Value::Null)).map(Value::to_text).filter(|v| !v.is_empty());
        match (key, value) {
            (None, Some(v)) => shell.set_env(&name, v),
            (None, None) => shell.remove_env(&name),
            (Some(_), _) if shell.system.os() != "windows" => {}
            // (Through .NET's own SetEnvironmentVariable in Windows PowerShell, which every Windows has: setx cut values
            // at 1024 characters, so a long Path set this way lost its end, and reg alone doesn't tell programs started
            // after that it changed)
            (Some(_), value) => {
                let target = if target == "machine" { "Machine" } else { "User" };
                let value = value.map(|v| crate::translate::ps_quoted(&v)).unwrap_or_else(|| "$null".into());
                let script = format!("[Environment]::SetEnvironmentVariable({}, {value}, '{target}')", crate::translate::ps_quoted(&name));
                if program_output(shell, "powershell", &["-NoProfile", "-NonInteractive", "-Command", &script])?.is_none_or(|(code, _)| code != 0) {
                    return failed("env-var", format!("couldn't set {name} for the {}", target.to_lowercase()));
                }
            }
        }
        return Ok(());
    }
    let value = match key {
        None => shell.env_var(&name).map(String::from),
        Some(_) if shell.system.os() != "windows" => None,
        Some(key) => program_output(shell, "reg", &["query", key, "/v", &name])?.and_then(|(code, text)| {
            // ("    Path    REG_EXPAND_SZ    C:\\..." on the line naming it)
            (code == 0).then(|| text.lines().find_map(|l| l.split_once("REG_").and_then(|(_, rest)| rest.split_once("    ")).map(|(_, v)| v.trim().to_string()))).flatten()
        }),
    };
    shell.emit(out, value.map(Value::Str).unwrap_or(Value::Null));
    Ok(())
}

/// `ps-modules [--loaded] [names]`: PowerShell's modules installed on this computer, as Get-Module -ListAvailable:
/// Name, Version and Path, from the PSModulePath's folders (or PowerShell's usual ones). None are loaded here.
pub fn ps_modules(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = super::Args::parse("ps-modules", call.args, &call.bare, &["loaded"])?;
    let names: Vec<String> = args.rest.iter().flat_map(|v| v.clone().into_items()).map(|v| v.to_text()).collect();
    if args.has("loaded") {
        // (Pester, when the runner is built in, is always loaded)
        #[cfg(feature = "pester")]
        if names.iter().any(|n| crate::glob::matches(n, "Pester", true)) {
            shell.emit(out, crate::pester::module());
        }
        return Ok(());
    }
    let mut found_pester = false;
    let home = shell.home().unwrap_or_default();
    let windows = shell.system.os() == "windows";
    let separator = shell.system.path_style().list_separator();
    let mut roots: Vec<std::path::PathBuf> = shell.env_var("PSModulePath").unwrap_or_default().split(separator).filter(|p| !p.is_empty()).map(std::path::PathBuf::from).collect();
    if roots.is_empty() {
        if windows {
            roots.push(home.join("Documents").join("PowerShell").join("Modules"));
            roots.push(std::path::PathBuf::from(shell.env_var("ProgramFiles").unwrap_or("C:\\Program Files")).join("PowerShell").join("Modules"));
        } else {
            roots.push(home.join(".local/share/powershell/Modules"));
            roots.push("/usr/local/share/powershell/Modules".into());
            roots.push("/opt/microsoft/powershell/7/Modules".into());
        }
    }
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        let mut modules: Vec<_> = entries.flatten().filter(|e| e.path().is_dir()).collect();
        modules.sort_by_key(|e| e.file_name());
        for module in modules {
            let name = module.file_name().to_string_lossy().into_owned();
            if !names.is_empty() && !names.iter().any(|n| crate::glob::matches(n, &name, true)) {
                continue;
            }
            // (A module's versions are folders of their own, each with Name.psd1; or the manifest is at its top)
            let mut versions: Vec<(Vec<i64>, std::path::PathBuf)> = std::fs::read_dir(module.path())
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|v| crate::value::parse_version(&v.file_name().to_string_lossy()).map(|n| (n, v.path())))
                .filter(|(_, p)| p.join(format!("{name}.psd1")).exists() || p.join(format!("{name}.psm1")).exists())
                .collect();
            if versions.is_empty() && module.path().join(format!("{name}.psd1")).exists() {
                let manifest = std::fs::read_to_string(module.path().join(format!("{name}.psd1"))).unwrap_or_default();
                let version = manifest
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("ModuleVersion").and_then(|r| r.split(['\'', '"']).nth(1)).and_then(crate::value::parse_version))
                    .unwrap_or_else(|| vec![0, 0]);
                versions.push((version, module.path()));
            }
            versions.sort_by(|a, b| crate::value::compare_versions(&b.0, &a.0));
            for (version, path) in versions {
                let mut map = crate::value::Map::new();
                map.insert("Name", Value::Str(name.clone()));
                map.insert("Version", Value::Version(version));
                map.insert("Path", Value::Str(crate::value::path_text(&path.join(format!("{name}.psd1")))));
                map.insert("ModuleBase", Value::Str(crate::value::path_text(&path)));
                found_pester |= name.eq_ignore_ascii_case("pester");
                shell.emit(out, Value::map(map));
            }
        }
    }
    // (Pester's tests run with the runner built in when PowerShell's Pester isn't installed)
    #[cfg(feature = "pester")]
    if !found_pester && (names.is_empty() || names.iter().any(|n| crate::glob::matches(n, "Pester", true))) {
        shell.emit(out, crate::pester::module());
    }
    let _ = found_pester;
    Ok(())
}

/// `ps-block text`: PowerShell's text translated as a block, as [scriptblock]::Create makes one.
pub fn ps_block(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let Some(text) = call.args.first().map(Value::to_text) else { return failed("ps-block", "needs PowerShell's text") };
    let translated = crate::translate::powershell(&text).map_err(|e| Flow::Fail(format!("ps-block: {e}")))?;
    let block = crate::parser::parse(&translated.text).map_err(|e| Flow::Fail(format!("ps-block: {e}")))?;
    shell.emit(out, Value::Block(std::rc::Rc::new(block)));
    Ok(())
}

pub fn clear(shell: &mut Shell, _call: Call, _out: &mut Out) -> Res<()> {
    shell.write_out("\x1b[H\x1b[2J\x1b[3J");
    Ok(())
}

pub fn help(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    if let Some(name) = call.args.first().map(Value::to_text) {
        return match super::usage(&name) {
            Some(usage) => {
                shell.write_out(&usage);
                Ok(())
            }
            None => failed("help", format!("no built-in command '{name}'")),
        };
    }
    let mut text = String::from(
        "Proxy Terminal: commands as in any shell (a | b, > file, a && b, a || b), $name for variables, let name = value,\n\
         if/else, for x in ..., while, loop, switch, fn name(a, --flag) { }, try/catch/finally, throw, exit.\n\
         Programs run by name; scripts by path (.proxsh, or .ps1 translated from PowerShell).\n\nBuilt-in commands:\n",
    );
    for command in super::all() {
        text.push_str(&format!("  {:<14} {}\n", command.name, command.about));
    }
    text.push_str("\n`<command> --help` says how to use one.\n");
    shell.write_out(&text);
    Ok(())
}

pub fn history(shell: &mut Shell, _call: Call, out: &mut Out) -> Res<()> {
    let lines: Vec<String> = shell.history.iter().enumerate().map(|(i, l)| format!("{:>5}  {l}", i + 1)).collect();
    for line in lines {
        shell.emit(out, Value::Str(line));
    }
    Ok(())
}

pub fn true_(_shell: &mut Shell, _call: Call, _out: &mut Out) -> Res<()> {
    Ok(())
}

pub fn false_(shell: &mut Shell, _call: Call, _out: &mut Out) -> Res<()> {
    shell.status = 1;
    Ok(())
}

#[cfg(test)]
#[path = "sys_tests.rs"]
mod tests;
