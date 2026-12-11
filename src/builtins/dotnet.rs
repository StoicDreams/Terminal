//! .NET's methods as a translated PowerShell script calls them, failing as .NET throws: `dotnet-string` (text's
//! Substring, Remove, Insert, IndexOf ...), `dotnet-list` (a collection's Peek, RemoveAt, Insert, a dictionary's Add
//! ...) and `dotnet` (a call mapped to one of Proxy Terminal's commands, checked first as .NET checks it: a file's
//! Copy, a text's parse ...). A failure stops the script where a catch takes it, its message .NET's exception's as
//! PowerShell writes it: `Exception calling "Substring" with "1" argument(s): "..."`.

use super::{Call, failed};
use crate::shell::{Flow, Out, Res, Shell};
use crate::value::Value;
use std::path::{Path, PathBuf};

/// The exception a .NET method's failure is in PowerShell.
pub fn exception(method: &str, argc: usize, inner: &str) -> Flow {
    Flow::Error(format!("Exception calling \"{method}\" with \"{argc}\" argument(s): \"{inner}\""))
}

/// A method called on $null, as PowerShell refuses it.
const NULL_METHOD: &str = "You cannot call a method on a null-valued expression.";

/// The .NET type a value is, as a method's failure names it.
fn type_of(value: &Value) -> String {
    match value {
        Value::Null => "System.Object".into(),
        Value::Bool(_) => "System.Boolean".into(),
        Value::Int(n) if i32::try_from(*n).is_ok() => "System.Int32".into(),
        Value::Int(_) => "System.Int64".into(),
        Value::Float(_) => "System.Double".into(),
        Value::Str(_) => "System.String".into(),
        Value::List(items) => items.borrow().type_name().into(),
        Value::Map(map) => map.borrow().1.type_name().into(),
        Value::File(f) if f.kind == crate::value::FileKind::Dir => "System.IO.DirectoryInfo".into(),
        Value::File(_) => "System.IO.FileInfo".into(),
        Value::Block(_) => "System.Management.Automation.ScriptBlock".into(),
        Value::Date(_) => "System.DateTime".into(),
        Value::Span(_) => "System.TimeSpan".into(),
        Value::Version(_) => "System.Version".into(),
    }
}

fn no_method(value: &Value, method: &str) -> Flow {
    Flow::Error(format!("Method invocation failed because [{}] does not contain a method named '{method}'.", type_of(value)))
}

/// A whole number argument, as .NET converts one.
fn whole(value: &Value) -> i64 {
    value.as_int().unwrap_or(0)
}

/// `dotnet-string METHOD value args...`: one of text's methods, as .NET's String has it (Substring, Remove, Insert,
/// IndexOf and LastIndexOf from a start, PadLeft, PadRight, Replace), failing as it throws. A list gives each item's
/// (PowerShell's member enumeration), and a .NET list (not an array) is changed where it is by Remove and Insert.
pub fn dotnet_string(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = call.args.into_iter();
    let (Some(method), Some(target)) = (args.next(), args.next()) else { return failed("dotnet-string", "needs a method and a value") };
    let method = method.to_text();
    let args: Vec<Value> = args.collect();
    // (A list's Insert and an ArrayList's Remove give nothing)
    match string_call(&method, &target, &args)? {
        Value::Null => {}
        result => shell.emit(out, result),
    }
    Ok(())
}

fn string_call(method: &str, target: &Value, args: &[Value]) -> Res<Value> {
    let argc = args.len();
    let text = match target {
        Value::Null => return Err(Flow::Error(NULL_METHOD.into())),
        Value::Str(s) => s.clone(),
        Value::List(items) => {
            let items = items.borrow().to_vec();
            return list_call(method, target, &items, args);
        }
        other => return Err(no_method(other, method)),
    };
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len() as i64;
    // (A StringBuilder's Insert, which a translated script keeps as text, is named Insert)
    let shown = if method.eq_ignore_ascii_case("insert-builder") { "Insert" } else { method };
    let fail = |inner: String| Err(exception(shown, argc, &inner));
    let non_negative = |name: &str, n: i64| format!("{name} ('{n}') must be a non-negative value. (Parameter '{name}')\nActual value was {n}.");
    let slice = |from: i64, to: i64| -> String { chars[from as usize..to as usize].iter().collect() };
    Ok(Value::Str(match (method.to_lowercase().as_str(), args) {
        ("substring", [start]) => {
            let start = whole(start);
            if start < 0 {
                return fail(non_negative("startIndex", start));
            }
            if start > len {
                return fail("startIndex cannot be larger than length of string. (Parameter 'startIndex')".into());
            }
            slice(start, len)
        }
        ("substring", [start, count]) => {
            let (start, count) = (whole(start), whole(count));
            if start < 0 {
                return fail(non_negative("startIndex", start));
            }
            if start > len {
                return fail("startIndex cannot be larger than length of string. (Parameter 'startIndex')".into());
            }
            if count < 0 {
                return fail(non_negative("length", count));
            }
            if start > len - count {
                return fail("Index and length must refer to a location within the string. (Parameter 'length')".into());
            }
            slice(start, start + count)
        }
        ("remove", [start]) => {
            let start = whole(start);
            if start < 0 {
                return fail("StartIndex cannot be less than zero. (Parameter 'startIndex')".into());
            }
            if start > len {
                return fail("startIndex cannot be larger than length of string. (Parameter 'startIndex')".into());
            }
            slice(0, start)
        }
        ("remove", [start, count]) => {
            let (start, count) = (whole(start), whole(count));
            if start < 0 {
                return fail(non_negative("startIndex", start));
            }
            if count < 0 {
                return fail(non_negative("count", count));
            }
            if count > len - start {
                return fail(format!("count ('{count}') must be less than or equal to '{}'. (Parameter 'count')\nActual value was {count}.", len - start));
            }
            slice(0, start) + &slice(start + count, len)
        }
        ("insert", [start, value]) => {
            let start = whole(start);
            if !(0..=len).contains(&start) {
                // (.NET reads the index as unsigned there, so -1 is 4294967295)
                let shown = start as u32;
                return fail(format!("startIndex ('{shown}') must be less than or equal to '{len}'. (Parameter 'startIndex')\nActual value was {shown}."));
            }
            slice(0, start) + &value.to_text() + &slice(start, len)
        }
        ("insert-builder", [start, value]) => {
            let start = whole(start);
            if !(0..=len).contains(&start) {
                return fail("Index was out of range. Must be non-negative and less than or equal to the size of the collection. (Parameter 'index')".into());
            }
            slice(0, start) + &value.to_text() + &slice(start, len)
        }
        ("indexof", [value, start]) | ("indexof", [value, start, _]) => {
            let start = whole(start);
            let count = match args.get(2) {
                Some(count) => whole(count),
                None => len - start,
            };
            if !(0..=len).contains(&start) {
                return fail("Index was out of range. Must be non-negative and less than or equal to the size of the collection. (Parameter 'startIndex')".into());
            }
            if count < 0 || count > len - start {
                return fail("Count must be positive and count must refer to a location within the string/array/collection. (Parameter 'count')".into());
            }
            let within = slice(start, start + count);
            let found = within.find(&value.to_text()).map(|at| within[..at].chars().count() as i64 + start).unwrap_or(-1);
            return Ok(Value::Int(found));
        }
        ("lastindexof", [value, start]) => {
            let start = whole(start);
            if len == 0 && (start == -1 || start == 0) {
                return Ok(Value::Int(-1));
            }
            if start < 0 || start > len {
                return fail("Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'startIndex')".into());
            }
            // (The length itself is read as the last character, as .NET does)
            let start = start.min(len - 1);
            let within = slice(0, start + 1);
            let found = within.rfind(&value.to_text()).map(|at| within[..at].chars().count() as i64).unwrap_or(-1);
            return Ok(Value::Int(found));
        }
        ("padleft" | "padright", [width]) | ("padleft" | "padright", [width, _]) => {
            let width = whole(width);
            if width < 0 {
                return fail(non_negative("totalWidth", width));
            }
            let fill = args.get(1).map(|c| c.to_text().chars().next().unwrap_or(' ')).unwrap_or(' ');
            let padding: String = std::iter::repeat_n(fill, (width - len).max(0) as usize).collect();
            if method.eq_ignore_ascii_case("padleft") { padding + &text } else { text + &padding }
        }
        ("replace", [old, new]) => {
            let old = old.to_text();
            if old.is_empty() {
                return fail("The value cannot be an empty string. (Parameter 'oldValue')".into());
            }
            text.replace(&old, &new.to_text())
        }
        _ => return Err(no_method(target, method)),
    }))
}

/// A string method called on a list: each item's, as PowerShell's member enumeration gives; a .NET list's own
/// Remove, Insert and IndexOf, changing it where it is; an array's Remove and Insert fail, as its size is fixed.
fn list_call(method: &str, target: &Value, items: &[Value], args: &[Value]) -> Res<Value> {
    let Value::List(held) = target else { return Err(no_method(target, method)) };
    let lower = method.to_lowercase();
    let array = held.borrow().kind.as_deref().is_none_or(|k| k.ends_with("[]"));
    let argc = args.len();
    match (lower.as_str(), args) {
        ("remove" | "insert", _) if array => Err(exception(method, argc, "Collection was of a fixed size.")),
        ("remove", [item]) => {
            let at = items.iter().position(|i| crate::value::equals_as_operator(i, item));
            if let Some(at) = at {
                held.borrow_mut().remove(at);
            }
            // (A generic list says whether it was there; an ArrayList says nothing)
            Ok(if held.borrow().kind.as_deref().is_some_and(|k| k.contains('`')) { Value::Bool(at.is_some()) } else { Value::Null })
        }
        ("insert", [at, item]) => {
            let at = whole(at);
            if !(0..=items.len() as i64).contains(&at) {
                return Err(exception(method, argc, "Index must be within the bounds of the List. (Parameter 'index')"));
            }
            held.borrow_mut().insert(at as usize, item.clone());
            Ok(Value::Null)
        }
        ("indexof", [item, start]) => {
            let start = whole(start);
            if !(0..=items.len() as i64).contains(&start) {
                return Err(exception(method, argc, "Index was out of range. Must be non-negative and less than or equal to the size of the collection. (Parameter 'index')"));
            }
            Ok(Value::Int(items[start as usize..].iter().position(|i| crate::value::equals_as_operator(i, item)).map_or(-1, |at| at as i64 + start)))
        }
        _ => {
            let mut results = Vec::new();
            for item in items {
                match item {
                    Value::Null => {}
                    other => results.push(string_call(method, other, args)?),
                }
            }
            Ok(Value::list(results))
        }
    }
}

/// `dotnet-list METHOD value args...`: one of a .NET collection's methods that fails as .NET throws: a queue's or
/// stack's Peek (its first or last item), a list's RemoveAt and Insert (changing it where it is), and a dictionary's
/// (`Add-dictionary`) or hashtable's (`Add-hashtable`) Add of a key it has.
pub fn dotnet_list(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = call.args.into_iter();
    let (Some(method), Some(target)) = (args.next(), args.next()) else { return failed("dotnet-list", "needs a method and a value") };
    let method = method.to_text();
    let args: Vec<Value> = args.collect();
    let shown = method.split('-').next().unwrap_or(&method).to_string();
    let argc = args.len();
    if matches!(target, Value::Null) {
        return Err(Flow::Error(NULL_METHOD.into()));
    }
    match (method.as_str(), &target, args.as_slice()) {
        ("Peek-queue" | "Peek-stack", Value::List(items), []) => {
            let items = items.borrow();
            let item = if method == "Peek-queue" { items.first() } else { items.last() };
            match item {
                Some(item) => shell.emit(out, item.clone()),
                None => return Err(exception(&shown, 0, if method == "Peek-queue" { "Queue empty." } else { "Stack empty." })),
            }
        }
        ("RemoveAt", Value::List(items), [at]) => {
            let at = whole(at);
            if !(0..items.borrow().len() as i64).contains(&at) {
                return Err(exception(&shown, argc, "Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'index')"));
            }
            items.borrow_mut().remove(at as usize);
        }
        ("Insert", Value::List(items), [at, item]) => {
            let at = whole(at);
            if !(0..=items.borrow().len() as i64).contains(&at) {
                return Err(exception(&shown, argc, "Index must be within the bounds of the List. (Parameter 'index')"));
            }
            items.borrow_mut().insert(at as usize, item.clone());
        }
        ("Add-dictionary" | "Add-hashtable", Value::Map(map), [key, value]) => {
            let name = key.to_text();
            let had = map.borrow().0.iter().find(|(k, _)| k.eq_ignore_ascii_case(&name)).map(|(k, _)| k.clone());
            if let Some(had) = had {
                let inner = if method == "Add-dictionary" {
                    format!("An item with the same key has already been added. Key: {name}")
                } else {
                    format!("Item has already been added. Key in dictionary: '{had}'  Key being added: '{name}'")
                };
                return Err(exception(&shown, argc, &inner));
            }
            map.borrow_mut().insert(name, value.clone());
        }
        (_, other, _) => return Err(no_method(other, &shown)),
    }
    Ok(())
}

/// `dotnet-call Type.Method ARGC command args...`: a .NET method a translated script calls, mapped to one of Proxy
/// Terminal's commands: checked first as .NET checks it (a file to read missing, one to copy to already there, text
/// that isn't a number ...), then run, its failure .NET's exception.
pub fn dotnet(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut words = call.args.into_iter();
    let (Some(name), Some(argc), Some(command)) = (words.next(), words.next(), words.next()) else {
        return failed("dotnet-call", "needs a method, its argument count and a command");
    };
    let name = name.to_text();
    // (A constructor is `.ctor`, as .NET names it)
    let method = match name.strip_suffix("..ctor") {
        Some(_) => ".ctor".to_string(),
        None => name.rsplit('.').next().unwrap_or(&name).to_string(),
    };
    let argc = argc.as_int().unwrap_or(0).max(0) as usize;
    let command = command.to_text();
    let args: Vec<Value> = words.collect();
    let bare: Vec<bool> = call.bare.iter().skip(3).copied().collect();
    let flag = |i: usize, a: &Value| bare.get(i).copied().unwrap_or(false) && matches!(a, Value::Str(s) if s.starts_with('-'));
    let flags: Vec<String> = args.iter().enumerate().filter(|(i, a)| flag(*i, a)).map(|(_, a)| a.to_text()).collect();
    let values: Vec<Value> = args.iter().enumerate().filter(|(i, a)| !flag(*i, a)).map(|(_, a)| a.clone()).collect();
    let error = |inner: String| -> Flow {
        match method.as_str() {
            // (The format operator's failure is PowerShell's own, not a method's)
            "-f" => Flow::Error(format!("Error formatting a string: {inner}.")),
            _ => exception(&method, argc, &inner),
        }
    };
    if let Some(message) = folder_failure(&name, &values) {
        return Err(Flow::Error(message));
    }
    if let Some(inner) = check(shell, &name, &flags, &values) {
        return Err(error(inner));
    }
    // (A value .NET gives that the command's doesn't: a boolean read from text)
    if name == "Convert.ToBoolean" {
        let value = values.first().cloned().unwrap_or(Value::Null);
        let truth = match &value {
            Value::Str(s) => s.trim().eq_ignore_ascii_case("true"),
            other => other.truthy(),
        };
        shell.emit(out, Value::Bool(truth));
        return Ok(());
    }
    let Some(run) = super::find(&command) else { return failed("dotnet-call", format!("no command '{command}'")) };
    let mut captured = Out::Capture(Vec::new());
    let status = shell.status;
    shell.status = 0;
    let result = super::invoke(shell, run, Call { name: command.clone(), args, bare, input: call.input }, &mut captured);
    let Out::Capture(values_out) = captured else { unreachable!("captured") };
    match result {
        Err(Flow::Fail(message) | Flow::Error(message)) => return Err(error(failure(&name, &values, &message))),
        Err(other) => return Err(other),
        Ok(()) if shell.status != 0 => return Err(error(failure(&name, &values, ""))),
        Ok(()) => {}
    }
    shell.status = status;
    if name == "Process.GetProcessById" && values_out.is_empty() {
        let id = values.first().map(Value::to_text).unwrap_or_default();
        return Err(error(format!("Process with an Id of {id} is not running.")));
    }
    for value in values_out {
        shell.emit(out, value);
    }
    Ok(())
}

/// `dotnet-check Type.Method ARGC args...`: a .NET method's arguments checked as .NET checks them, failing as it
/// throws, before the commands that give its value run (a month out of range, a negative wait, too few bytes ...).
pub fn dotnet_check(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let mut words = call.args.into_iter();
    let (Some(name), Some(argc)) = (words.next(), words.next()) else { return failed("dotnet-check", "needs a method and its argument count") };
    let name = name.to_text();
    let method = name.rsplit('.').next().unwrap_or(&name).to_string();
    let argc = argc.as_int().unwrap_or(0).max(0) as usize;
    let values: Vec<Value> = words.collect();
    match check(shell, &name, &[], &values) {
        Some(inner) => Err(exception(&method, argc, &inner)),
        None => Ok(()),
    }
}

/// .NET's Environment.SpecialFolder names, which GetFolderPath takes.
const SPECIAL_FOLDERS: &str = "Desktop, Programs, MyDocuments, Personal, Favorites, Startup, Recent, SendTo, StartMenu, MyMusic, MyVideos, DesktopDirectory, MyComputer, NetworkShortcuts, Fonts, Templates, CommonStartMenu, CommonPrograms, CommonStartup, CommonDesktopDirectory, ApplicationData, PrinterShortcuts, LocalApplicationData, InternetCache, Cookies, History, CommonApplicationData, Windows, System, ProgramFiles, MyPictures, UserProfile, SystemX86, ProgramFilesX86, CommonProgramFiles, CommonProgramFilesX86, CommonTemplates, CommonDocuments, CommonAdminTools, AdminTools, CommonMusic, CommonPictures, CommonVideos, Resources, LocalizedResources, CommonOemLinks, CDBurning";

/// GetFolderPath given a name that isn't a special folder's: PowerShell's failure to convert the argument.
fn folder_failure(name: &str, values: &[Value]) -> Option<String> {
    if name != "Environment.GetFolderPath" {
        return None;
    }
    let folder = values.first().map(Value::to_text).unwrap_or_default();
    if SPECIAL_FOLDERS.split(", ").any(|f| f.eq_ignore_ascii_case(folder.trim())) || folder.trim().parse::<i64>().is_ok() {
        return None;
    }
    Some(format!(
        "Cannot convert argument \"folder\", with value: \"{folder}\", for \"GetFolderPath\" to type \"System.Environment+SpecialFolder\": \"Cannot convert value \"{folder}\" to type \"System.Environment+SpecialFolder\". Error: \"Unable to match the identifier name {folder} to a valid enumerator name. Specify one of the following enumerator names and try again:\n{SPECIAL_FOLDERS}\"\""
    ))
}

/// A path's text as .NET reads it: whole, from the shell's folder.
fn full(shell: &Shell, value: &Value) -> PathBuf {
    shell.path(&value.to_text())
}

fn shown(path: &Path) -> String {
    crate::value::path_text(path)
}

/// Why .NET can't open a file to read (or a folder to list, `dir`), when it can't.
fn cant_read(shell: &Shell, value: &Value, dir: bool) -> Option<String> {
    if let Some(problem) = bad_path(value) {
        return Some(problem);
    }
    let path = full(shell, value);
    match (path.is_dir(), path.exists()) {
        (true, _) if !dir => Some(format!("Access to the path '{}' is denied.", shown(&path))),
        (true, _) => None,
        (false, true) if dir => Some(format!("Could not find a part of the path '{}'.", shown(&path))),
        (false, true) => None,
        (false, false) if !dir && path.parent().is_some_and(Path::is_dir) => Some(format!("Could not find file '{}'.", shown(&path))),
        (false, false) => Some(format!("Could not find a part of the path '{}'.", shown(&path))),
    }
}

/// Why .NET can't write a file, when it can't: its folder missing, or a folder there.
fn cant_write(shell: &Shell, value: &Value) -> Option<String> {
    if let Some(problem) = bad_path(value) {
        return Some(problem);
    }
    let path = full(shell, value);
    if path.is_dir() {
        return Some(format!("Access to the path '{}' is denied.", shown(&path)));
    }
    (!path.parent().is_some_and(Path::is_dir)).then(|| format!("Could not find a part of the path '{}'.", shown(&path)))
}

/// A path .NET refuses before looking: none, or empty.
fn bad_path(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some("Value cannot be null. (Parameter 'path')".into()),
        other if other.to_text().is_empty() => Some("The value cannot be an empty string. (Parameter 'path')".into()),
        _ => None,
    }
}

/// What .NET throws for a call, checked before the command runs: none when it would work.
fn check(shell: &Shell, name: &str, flags: &[String], values: &[Value]) -> Option<String> {
    let first = values.first().unwrap_or(&Value::Null);
    // (A conversion's text is its command's last argument, after its flags' values)
    let last = values.last().unwrap_or(&Value::Null);
    let has = |flag: &str| flags.iter().any(|f| f == flag);
    match name {
        "File.ReadAllText" | "File.ReadAllLines" | "File.ReadLines" | "File.ReadAllBytes" | "File.OpenRead" => cant_read(shell, first, false),
        "File.WriteAllText" | "File.WriteAllLines" | "File.WriteAllBytes" | "File.AppendAllText" | "File.AppendAllLines" => cant_write(shell, first),
        "File.Copy" | "File.Move" => {
            let to = values.get(1).unwrap_or(&Value::Null);
            if let Some(problem) = cant_read(shell, first, false).or_else(|| cant_write(shell, to)) {
                return Some(problem);
            }
            let target = full(shell, to);
            (target.exists() && has("-n")).then(|| format!("The file '{}' already exists.", shown(&target)))
        }
        "File.Delete" => {
            let path = full(shell, first);
            bad_path(first).or_else(|| {
                if path.is_dir() {
                    Some(format!("Access to the path '{}' is denied.", shown(&path)))
                } else {
                    (!path.parent().is_some_and(Path::is_dir)).then(|| format!("Could not find a part of the path '{}'.", shown(&path)))
                }
            })
        }
        "Directory.GetFiles" | "Directory.GetDirectories" | "Directory.SetCurrentDirectory" => cant_read(shell, first, true),
        "Directory.Delete" => cant_read(shell, first, true).or_else(|| {
            let path = full(shell, first);
            let empty = std::fs::read_dir(&path).map(|mut d| d.next().is_none()).unwrap_or(true);
            (!empty && !has("-r")).then(|| format!("Directory not empty : '{}'", shown(&path)))
        }),
        "Path.GetFullPath" => bad_path(first),
        "DateTime.DaysInMonth" => {
            let (year, month) = (whole(first), values.get(1).map(whole).unwrap_or(0));
            if !(1..=12).contains(&month) {
                Some(format!("Month must be between one and twelve. (Parameter 'month')\nActual value was {month}."))
            } else {
                (!(1..=9999).contains(&year)).then(|| "Year must be between 1 and 9999. (Parameter 'year')".into())
            }
        }
        "Thread.Sleep" => {
            let ms = whole(first);
            (ms < -1).then(|| format!("millisecondsTimeout ('{ms}') must be greater than or equal to '-1'. (Parameter 'millisecondsTimeout')\nActual value was {ms}."))
        }
        "BitConverter.ToInt32" | "BitConverter.ToInt64" | "BitConverter.ToUInt32" => {
            let size = if name.ends_with("64") { 8 } else { 4 };
            let count = first.clone().into_items().len() as i64;
            let at = values.get(1).map(whole).unwrap_or(0);
            if at < 0 || at >= count {
                Some("Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'startIndex')".into())
            } else {
                (count - at < size).then(|| "The array starting from the specified index is not long enough to read a value of the specified type. (Parameter 'value')".into())
            }
        }
        "Regex..ctor" => super::regex(&last.to_text()).err(),
        // (A program not found as .NET starts one: by its path, or on the PATH)
        "Process.Start" => {
            // (A ProcessStartInfo names its program by FileName; with UseShellExecute the computer opens what it names)
            if let Value::Map(_) = first
                && first.field("UseShellExecute").is_some_and(|v| v.truthy())
            {
                return None;
            }
            let program = match first {
                Value::Map(_) => first.field("FileName").map(|v| v.to_text()).unwrap_or_default(),
                other => other.to_text(),
            };
            let path = shell.env_var("PATH").unwrap_or_default().to_string();
            shell.system.find(&program, &path, &shell.cwd).is_none().then(|| {
                format!("An error occurred trying to start process '{program}' with working directory '{}'. No such file or directory", crate::value::path_text(&shell.cwd))
            })
        }
        "Directory.CreateDirectory" => {
            let path = full(shell, first);
            bad_path(first).or_else(|| path.is_file().then(|| format!("The file '{}' already exists.", shown(&path))))
        }
        "Convert.ToInt32" | "Convert.ToInt64" | "Convert.ToInt16" => {
            let (least, most, called) = match name {
                "Convert.ToInt16" => (i64::from(i16::MIN), i64::from(i16::MAX), "an Int16"),
                "Convert.ToInt32" => (i64::from(i32::MIN), i64::from(i32::MAX), "an Int32"),
                _ => (i64::MIN, i64::MAX, "an Int64"),
            };
            match last {
                Value::Str(s) => match s.trim().parse::<i128>() {
                    Ok(n) if (i128::from(least)..=i128::from(most)).contains(&n) => None,
                    Ok(_) => Some(format!("Value was either too large or too small for {called}.")),
                    Err(_) if !s.trim().is_empty() && s.trim().trim_start_matches(['-', '+']).chars().all(|c| c.is_ascii_digit()) => {
                        Some(format!("Value was either too large or too small for {called}."))
                    }
                    Err(_) => Some(format!("The input string '{s}' was not in a correct format.")),
                },
                Value::Float(f) if !(least as f64..=most as f64).contains(&f.round()) => Some(format!("Value was either too large or too small for {called}.")),
                _ => None,
            }
        }
        "Convert.ToDouble" => match last {
            Value::Str(s) if s.trim().parse::<f64>().is_err() => Some(format!("The input string '{s}' was not in a correct format.")),
            _ => None,
        },
        "Convert.ToBoolean" => match last {
            Value::Str(s) if !matches!(s.trim().to_lowercase().as_str(), "true" | "false") => Some(format!("String '{s}' was not recognized as a valid Boolean.")),
            _ => None,
        },
        "Convert.FromBase64String" => {
            let text: String = last.to_text().chars().filter(|c| !c.is_whitespace()).collect();
            let body = text.trim_end_matches('=');
            let valid = text.len().is_multiple_of(4)
                && text.len() - body.len() <= 2
                && body.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/');
            (!valid).then(|| "The input is not a valid Base-64 string as it contains a non-base 64 character, more than two padding characters, or an illegal character among the padding characters.".into())
        }
        "Guid.Parse" => {
            let text = last.to_text();
            let text = text.trim();
            let inner = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')).or_else(|| text.strip_prefix('(').and_then(|t| t.strip_suffix(')'))).unwrap_or(text);
            let hex = |s: &str| s.chars().all(|c| c.is_ascii_hexdigit());
            let parts: Vec<&str> = inner.split('-').collect();
            let valid = (parts.len() == 1 && inner.len() == 32 && hex(inner) && inner == text)
                || (parts.len() == 5 && parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(|p| hex(p)));
            (!valid).then(|| "Unrecognized Guid format.".into())
        }
        _ => None,
    }
}

/// What .NET throws for a call whose command failed (`message` its failure): the text it couldn't read as a date,
/// a program it couldn't start ...
fn failure(name: &str, values: &[Value], message: &str) -> String {
    let first = values.first().map(Value::to_text).unwrap_or_default();
    match name {
        "Regex.Match" | "Regex.Matches" | "Regex.Replace" | "Regex.Split" => super::regex(&first).err().unwrap_or_else(|| message.to_string()),
        "Queue.Dequeue" => "Queue empty.".into(),
        // (A format .NET can't read: its reason, without the format operator's words around it)
        "Value.ToString" => message.trim_start_matches("Error formatting a string: ").strip_suffix('.').unwrap_or(message).to_string(),
        "Stack.Pop" => "Stack empty.".into(),
        "TimeSpan.Parse" => format!("String '{first}' was not recognized as a valid TimeSpan."),
        "DateTime.ParseExact" => format!("String '{first}' was not recognized as a valid DateTime."),
        "DateTime.Parse" => date_failure(&first),
        "Process.GetProcessById" => format!("Process with an Id of {first} is not running."),
        "Process.Start" => message.split_once(": ").map(|(_, m)| m.to_string()).unwrap_or_else(|| message.to_string()),
        "String.Format" | "-f" if message.contains("index") || message.contains("argument") => "Index (zero based) must be greater than or equal to zero and less than the size of the argument list.".into(),
        "String.Format" | "-f" => "Input string was not in a correct format.".into(),
        _ => message.split_once(": ").map(|(_, m)| m.to_string()).unwrap_or_else(|| message.to_string()),
    }
}

/// Why .NET's DateTime.Parse can't read text: a word it doesn't know, by where it starts, else the whole text.
pub fn date_failure(text: &str) -> String {
    const WORDS: [&str; 29] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec", "mon", "tue", "wed", "thu", "fri", "sat", "sun", "am", "pm", "t", "z",
        "gmt", "utc", "sept", "june", "july", "march",
    ];
    for (i, c) in text.char_indices() {
        if c.is_alphabetic() && (i == 0 || !text[..i].chars().last().is_some_and(char::is_alphabetic)) {
            let word: String = text[i..].chars().take_while(|c| c.is_alphabetic()).collect::<String>().to_lowercase();
            let known = WORDS.iter().any(|w| word == *w || (w.len() >= 3 && word.starts_with(w) && word.len() > 3));
            if !known {
                return format!("The string '{text}' was not recognized as a valid DateTime. There is an unknown word starting at index '{}'.", text[..i].chars().count());
            }
        }
    }
    format!("String '{text}' was not recognized as a valid DateTime.")
}

/// `dotnet-target [--check] [--method NAME] value`: the value a translated script calls a method on, as it is, failing
/// when it's null: "You cannot call a method on a null-valued expression." With `--method`, a string's method (one
/// only text has, which a list's items take by PowerShell's member enumeration) also fails on an empty list, which
/// has no item to take it. With `--check`, nothing is put out: only checked, before a method changing it.
pub fn dotnet_target(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let (mut check, mut method, mut value) = (false, None, None);
    let mut args = call.args.into_iter().zip(call.bare.into_iter().chain(std::iter::repeat(false)));
    while let Some((arg, bare)) = args.next() {
        match (bare, arg.to_text().as_str()) {
            (true, "--check") => check = true,
            (true, "--method") => method = args.next().map(|(m, _)| m.to_text()),
            _ => value = Some(arg),
        }
    }
    match value {
        None | Some(Value::Null) => Err(Flow::Error(NULL_METHOD.into())),
        Some(Value::List(items)) if method.is_some() && items.borrow().is_empty() => Err(no_method(&Value::List(items.clone()), method.as_deref().unwrap_or_default())),
        Some(_) if check => Ok(()),
        Some(value) => {
            shell.emit(out, value);
            Ok(())
        }
    }
}

/// `dotnet-inner text`: an error's own reason, as a trap's `$_` is: the .NET exception's message inside PowerShell's
/// `Exception calling "M" with "N" argument(s): "..."`, else the text as it is.
pub fn dotnet_inner(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let text = call.args.first().map(Value::to_text).unwrap_or_default();
    let inner = text
        .strip_prefix("Exception calling \"")
        .and_then(|rest| rest.split_once(" argument(s): \""))
        .and_then(|(_, rest)| rest.strip_suffix('"'))
        .map(str::to_string)
        .unwrap_or(text);
    shell.emit(out, Value::Str(inner));
    Ok(())
}

/// The message a translated script's index past a list's end fails with, as .NET's: an array's bounds, or a
/// collection's index.
pub fn index_failure(array: bool) -> String {
    if array {
        "Index was outside the bounds of the array.".into()
    } else {
        "Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'index')".into()
    }
}

#[cfg(test)]
#[path = "dotnet_tests.rs"]
mod tests;

/// `stopwatch new [--start] | start | stop | restart | reset | elapsed | ms | running stopwatch`: .NET's Stopwatch, as a
/// translated script's `[Diagnostics.Stopwatch]::StartNew()` makes one: started and stopped where it's held, its time
/// read as it is now (Elapsed a length of time, ElapsedMilliseconds a whole number).
pub fn stopwatch(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = call.args.into_iter();
    let Some(action) = args.next().map(|a| a.to_text()) else { return failed("stopwatch", "needs what to do") };
    let now = shell.system.now_ms();
    if action == "new" {
        let started = args.next().is_some_and(|a| a.to_text() == "--start");
        let mut map = crate::value::Map::new();
        map.insert("IsRunning", Value::Bool(started));
        map.insert("PSStarted", Value::Int(now));
        map.insert("PSKept", Value::Int(0));
        map.insert("ToString", Value::from("System.Diagnostics.Stopwatch"));
        shell.emit(out, Value::map(map));
        return Ok(());
    }
    let Some(Value::Map(watch)) = args.next() else { return failed("stopwatch", "needs a stopwatch") };
    let field = |name: &str| watch.borrow().get(name).and_then(Value::as_int).unwrap_or(0);
    let running = matches!(watch.borrow().get("IsRunning"), Some(Value::Bool(true)));
    let elapsed = field("PSKept") + if running { now - field("PSStarted") } else { 0 };
    let set = |running: bool, kept: i64| {
        let mut map = watch.borrow_mut();
        map.insert("IsRunning", Value::Bool(running));
        map.insert("PSStarted", Value::Int(now));
        map.insert("PSKept", Value::Int(kept));
    };
    match action.as_str() {
        "start" if !running => set(true, elapsed),
        "start" => {}
        "stop" => set(false, elapsed),
        "restart" => set(true, 0),
        "reset" => set(false, 0),
        "elapsed" => shell.emit(out, Value::Span(elapsed as f64 / 1000.0)),
        "ms" => shell.emit(out, Value::Int(elapsed)),
        "running" => shell.emit(out, Value::Bool(running)),
        other => return failed("stopwatch", format!("no action {other}")),
    }
    Ok(())
}
