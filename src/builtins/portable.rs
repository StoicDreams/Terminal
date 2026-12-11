//! Commands for PowerShell's portable cmdlets that Proxy Terminal's others don't cover: variables by name, Tee-Object,
//! Compare-Object, ConvertFrom-StringData, Test-Json, Get-Uptime, Clear-Content, Unblock-File, Get-Verb and
//! PowerShell's data files.

use super::{Args, Call, failed, path_of, subjects};
use crate::shell::{Flow, Out, Res, Shell, collapse, fold_case, values_text};
use crate::value::{Map, MapKind, Value, equals};

/// A PowerShell variable's object, as Get-Variable gives it: its Name and Value, shown as PowerShell shows one.
fn variable_object(name: &str, value: Value) -> Value {
    let mut map = Map::new();
    map.insert("Name", Value::Str(name.to_string()));
    map.insert("Value", value);
    map.insert("PSView", Value::Str("entry".into()));
    Value::map(map)
}

/// A scope as PowerShell names it: (whether a variable is set in the outermost scope, as `$global:` and `$script:`
/// are here, and whether it's read only from there, as only Global's are).
fn outermost(scope: Option<String>) -> Res<(bool, bool)> {
    match scope.as_deref().map(str::to_lowercase).as_deref() {
        None | Some("local" | "private" | "0") => Ok((false, false)),
        Some("script") => Ok((true, false)),
        Some("global") => Ok((true, true)),
        Some(_) => failed("ps-var", format!("no scope '{}' (Global, Script or Local)", scope.unwrap_or_default())),
    }
}

/// `ps-var get|set|new|clear [--scope s] [--value-only] [--passthru] [--force] names [value]`: PowerShell's variable
/// cmdlets, the names as PowerShell writes them (any case, wildcards for get).
pub fn ps_var(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("ps-var", call.args, &call.bare, &["scope=", "value-only", "passthru", "force"])?;
    let mut rest = args.take_rest().into_iter();
    let action = rest.next().map(|a| a.to_text()).unwrap_or_default();
    let (global, only_global) = outermost(args.text("scope"))?;
    let has = |shell: &Shell, name: &str| if only_global { shell.has_global(name) } else { shell.has_var(name) };
    match action.as_str() {
        "get" | "clear" => {
            let names: Vec<String> = rest.flat_map(Value::into_items).map(|n| n.to_text()).collect();
            let mut missing = Vec::new();
            for written in names {
                let found: Vec<(String, String)> = if crate::glob::is_pattern(&written) {
                    // (The pattern as written, in small letters: as a variable's name, its `*` and `?` would be made
                    // part of a name, matching none)
                    let pattern = written.to_lowercase();
                    shell.variable_names().into_iter().filter(|n| crate::glob::matches(&pattern, n, true)).map(|n| (n.clone(), n)).collect()
                } else {
                    let name = crate::translate::variable_name(&written);
                    if has(shell, &name) { vec![(written.clone(), name)] } else { Vec::new() }
                };
                if found.is_empty() && !crate::glob::is_pattern(&written) {
                    missing.push(written);
                    continue;
                }
                for (shown, name) in found {
                    if action == "clear" {
                        if only_global { shell.set_global(&name, Value::Null) } else { shell.set_var_anywhere(&name, Value::Null) }
                        if args.has("passthru") {
                            shell.emit(out, variable_object(&shown, Value::Null));
                        }
                        continue;
                    }
                    let value = if only_global { shell.get_global(&name) } else { shell.get_var(&name) };
                    if args.has("value-only") {
                        shell.emit(out, value);
                    } else {
                        shell.emit(out, variable_object(&shown, value));
                    }
                }
            }
            match missing.first() {
                Some(name) => failed("ps-var", format!("Cannot find a variable with the name '{name}'.")),
                None => Ok(()),
            }
        }
        "set" | "new" => {
            let Some(written) = rest.next().map(|n| n.to_text()) else { return failed("ps-var", "needs a variable's name") };
            let value = rest.next().unwrap_or(Value::Null);
            let name = crate::translate::variable_name(&written);
            // (New-Variable minds only the scope it makes the variable in)
            if action == "new" && !args.has("force") && (if global { shell.has_global(&name) } else { shell.has_local(&name) }) {
                return failed("ps-var", format!("A variable with name '{written}' already exists."));
            }
            if global {
                shell.set_global(&name, value.clone());
            } else {
                shell.set_var(&name, value.clone());
            }
            if args.has("passthru") {
                shell.emit(out, variable_object(&written, value));
            }
            Ok(())
        }
        other => failed("ps-var", format!("no action '{other}' (get, set, new or clear)")),
    }
}

/// `tee [-a] [--var name] [file]`: the input passed on, and kept in a file (as save writes it) or a variable too,
/// as Tee-Object does.
pub fn tee(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("tee", call.args, &call.bare, &["a|append", "var="])?;
    let rest = args.take_rest();
    let items: Vec<Value> = call.input.unwrap_or_default();
    if let Some(file) = rest.first() {
        let path = path_of(shell, file)?;
        let text = values_text(&items);
        let written = if args.has("append") { super::fs::append(&path, text.as_bytes()) } else { super::fs::write_whole(&path, text.as_bytes()) };
        written.or_else(|e| failed("tee", format!("{}: {e}", file.to_text())))?;
    }
    if let Some(name) = args.text("var") {
        shell.set_var(&name, collapse(items.clone()));
    }
    for item in items {
        shell.emit(out, item);
    }
    Ok(())
}

/// A value Compare-Object compares: the item, and what it's compared by (its properties', or itself).
struct Entry {
    item: Value,
    keys: Vec<Value>,
}

/// `compare [--include-equal] [--exclude-different] [--passthru] [-c] [--sync n] [--property names] reference
/// [difference]`: what's in one list and not the other, as Compare-Object says it (SideIndicator `<=` for the
/// reference's, `=>` for the difference's, `==` for both), the difference piped in or given second.
pub fn compare(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("compare", call.args, &call.bare, &["include-equal", "exclude-different", "passthru", "c|case-sensitive", "sync=", "property="])?;
    let mut rest = args.take_rest().into_iter();
    let Some(reference) = rest.next() else { return failed("compare", "needs the reference list") };
    let difference = match call.input {
        Some(items) => items,
        None => rest.next().map(Value::into_items).unwrap_or_default(),
    };
    let properties: Option<Vec<String>> = args.value("property").map(|p| p.clone().into_items().iter().map(Value::to_text).collect());
    let case_sensitive = args.has("case-sensitive");
    let window = args.number("compare", "sync")?.map(|n| n.max(0) as usize).unwrap_or(usize::MAX);
    let exclude_different = args.has("exclude-different");
    let include_equal = args.has("include-equal") || exclude_different;
    let entry = |item: Value| -> Entry {
        let keys: Vec<Value> = match &properties {
            Some(names) => names.iter().map(|n| item.field(n).unwrap_or(Value::Null)).collect(),
            None => vec![item.clone()],
        };
        let keys = if case_sensitive { keys } else { keys.into_iter().map(fold_case).collect() };
        Entry { item, keys }
    };
    let same = |a: &Entry, b: &Entry| a.keys.len() == b.keys.len() && a.keys.iter().zip(&b.keys).all(|(x, y)| equals(x, y));
    let shown = |entry: &Entry, side: &str| -> Value {
        if args.has("passthru") {
            return match &entry.item {
                Value::Map(map) => {
                    let mut map = map.borrow().clone();
                    map.insert("SideIndicator", Value::Str(side.into()));
                    Value::map(map)
                }
                other => other.clone(),
            };
        }
        let mut map = Map::new();
        match &properties {
            Some(names) => names.iter().for_each(|n| map.insert(n.clone(), entry.item.field(n).unwrap_or(Value::Null))),
            None => map.insert("InputObject", entry.item.clone()),
        }
        map.insert("SideIndicator", Value::Str(side.into()));
        Value::map(map)
    };
    // (PowerShell's way: each new pair is matched with the other side's unmatched ones, within the sync window)
    let mut references = reference.into_items().into_iter().map(entry).collect::<Vec<_>>().into_iter();
    let mut differences = difference.into_iter().map(entry).collect::<Vec<_>>().into_iter();
    let (mut reference_backlog, mut difference_backlog): (Vec<Entry>, Vec<Entry>) = (Vec::new(), Vec::new());
    let mut found: Vec<Value> = Vec::new();
    loop {
        let (mut r, mut d) = (references.next(), differences.next());
        if r.is_none() && d.is_none() {
            break;
        }
        if let (Some(a), Some(b)) = (&r, &d)
            && same(a, b)
        {
            if include_equal {
                found.push(shown(a, "=="));
            }
            continue;
        }
        if let Some(b) = &d
            && let Some(at) = reference_backlog.iter().position(|a| same(a, b))
        {
            let matched = reference_backlog.remove(at);
            if include_equal {
                found.push(shown(&matched, "=="));
            }
            d = None;
        }
        if let Some(a) = &r
            && let Some(at) = difference_backlog.iter().position(|b| same(a, b))
        {
            difference_backlog.remove(at);
            if include_equal {
                found.push(shown(a, "=="));
            }
            r = None;
        }
        if let Some(b) = d {
            difference_backlog.push(b);
            if difference_backlog.len() > window {
                let oldest = difference_backlog.remove(0);
                if !exclude_different {
                    found.push(shown(&oldest, "=>"));
                }
            }
        }
        if let Some(a) = r {
            reference_backlog.push(a);
            if reference_backlog.len() > window {
                let oldest = reference_backlog.remove(0);
                if !exclude_different {
                    found.push(shown(&oldest, "<="));
                }
            }
        }
    }
    if !exclude_different {
        found.extend(difference_backlog.iter().map(|b| shown(b, "=>")));
        found.extend(reference_backlog.iter().map(|a| shown(a, "<=")));
    }
    for value in found {
        shell.emit(out, value);
    }
    Ok(())
}

/// Text with .NET's regular expression escapes (`\n`, `\t`, `\\`, `\x41`, `A` ...) read, as Regex.Unescape
/// reads them.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(next) = chars.next() else {
            out.push('\\');
            break;
        };
        let hex = |chars: &mut std::iter::Peekable<std::str::Chars>, n: usize| -> Option<char> {
            let digits: String = (0..n).filter_map(|_| chars.next_if(char::is_ascii_hexdigit)).collect();
            u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32)
        };
        match next {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            'f' => out.push('\x0c'),
            'v' => out.push('\x0b'),
            'e' => out.push('\x1b'),
            'x' => out.extend(hex(&mut chars, 2)),
            'u' => out.extend(hex(&mut chars, 4)),
            other => out.push(other),
        }
    }
    out
}

/// `from-string-data [-d delimiter] [texts]`: each text's `name = value` lines as a hashtable, as
/// ConvertFrom-StringData reads them (blank lines and `#` comments skipped, escapes read).
pub fn from_string_data(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("from-string-data", call.args, &call.bare, &["d|delimiter="])?;
    let delimiter = args.text("delimiter").and_then(|d| d.chars().next()).unwrap_or('=');
    for text in subjects(call.input, args.take_rest()) {
        let mut map = Map::table();
        for line in text.to_text().lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((name, value)) = line.split_once(delimiter) else {
                return failed("from-string-data", format!("Data line '{line}' is not in 'name{delimiter}value' format. "));
            };
            let name = unescape(name.trim());
            if map.keys().any(|k| k.eq_ignore_ascii_case(&name)) {
                return failed("from-string-data", format!("Data item '{name}' in line '{line}' is already defined. "));
            }
            map.insert(name, Value::Str(unescape(value.trim())));
        }
        shell.emit(out, Value::map(map));
    }
    Ok(())
}

/// Whether text is one JSON value, as strict as RFC 8259 (no comments, trailing commas or single quotes).
fn json_valid(text: &str) -> bool {
    fn ws(b: &[u8], mut i: usize) -> usize {
        while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        i
    }
    fn value(b: &[u8], i: usize, depth: usize) -> Option<usize> {
        if depth > 1000 {
            return None;
        }
        let i = ws(b, i);
        match *b.get(i)? {
            b'{' => {
                let mut i = ws(b, i + 1);
                if b.get(i) == Some(&b'}') {
                    return Some(i + 1);
                }
                loop {
                    if b.get(i) != Some(&b'"') {
                        return None;
                    }
                    i = ws(b, string(b, i)?);
                    if b.get(i) != Some(&b':') {
                        return None;
                    }
                    i = ws(b, value(b, i + 1, depth + 1)?);
                    match b.get(i)? {
                        b',' => i = ws(b, i + 1),
                        b'}' => return Some(i + 1),
                        _ => return None,
                    }
                }
            }
            b'[' => {
                let mut i = ws(b, i + 1);
                if b.get(i) == Some(&b']') {
                    return Some(i + 1);
                }
                loop {
                    i = ws(b, value(b, i, depth + 1)?);
                    match b.get(i)? {
                        b',' => i += 1,
                        b']' => return Some(i + 1),
                        _ => return None,
                    }
                }
            }
            b'"' => string(b, i),
            b't' => b[i..].starts_with(b"true").then_some(i + 4),
            b'f' => b[i..].starts_with(b"false").then_some(i + 5),
            b'n' => b[i..].starts_with(b"null").then_some(i + 4),
            b'-' | b'0'..=b'9' => number(b, i),
            _ => None,
        }
    }
    fn string(b: &[u8], i: usize) -> Option<usize> {
        let mut i = i + 1;
        loop {
            match *b.get(i)? {
                b'"' => return Some(i + 1),
                b'\\' => match *b.get(i + 1)? {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => i += 2,
                    b'u' if b.len() >= i + 6 && b[i + 2..i + 6].iter().all(u8::is_ascii_hexdigit) => i += 6,
                    _ => return None,
                },
                0..=0x1f => return None,
                _ => i += 1,
            }
        }
    }
    fn number(b: &[u8], mut i: usize) -> Option<usize> {
        let digits = |b: &[u8], mut i: usize| -> (usize, usize) {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            (i, i - start)
        };
        if b[i] == b'-' {
            i += 1;
        }
        let (end, n) = digits(b, i);
        if n == 0 || (n > 1 && b[i] == b'0') {
            return None;
        }
        i = end;
        if b.get(i) == Some(&b'.') {
            let (end, n) = digits(b, i + 1);
            if n == 0 {
                return None;
            }
            i = end;
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            i += 1;
            if matches!(b.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            let (end, n) = digits(b, i);
            if n == 0 {
                return None;
            }
            i = end;
        }
        Some(i)
    }
    let b = text.as_bytes();
    value(b, 0, 0).is_some_and(|end| ws(b, end) == b.len())
}

/// `test-json [--path] [text]`: whether text (or a file's, with --path) is JSON, saying so on the errors when it
/// isn't, as Test-Json does.
pub fn test_json(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("test-json", call.args, &call.bare, &["path"])?;
    let mut bad = None;
    for value in subjects(call.input, args.take_rest()) {
        let text = if args.has("path") {
            let path = path_of(shell, &value)?;
            match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(_) => {
                    bad = Some(format!("Cannot find path '{}' because it does not exist.", crate::value::path_text(&path)));
                    continue;
                }
            }
        } else {
            value.to_text()
        };
        if text.is_empty() {
            bad = Some("Cannot bind argument to parameter 'Json' because it is an empty string.".into());
            continue;
        }
        let valid = json_valid(&text);
        if !valid {
            // (Stopping at an error, as -ErrorAction Stop does, it puts out nothing)
            if shell.options.stop_on_error {
                return failed("test-json", "Cannot parse the JSON.");
            }
            bad = Some("Cannot parse the JSON.".into());
        }
        shell.emit(out, Value::Bool(valid));
    }
    match bad {
        Some(message) => failed("test-json", message),
        None => Ok(()),
    }
}

/// `uptime [--since]`: how long the computer has been on, or since when, as Get-Uptime says.
pub fn uptime(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("uptime", call.args, &call.bare, &["since"])?;
    let ms = shell.system.uptime_ms().or_else(|e| failed("uptime", e))?;
    if args.has("since") {
        let now = shell.system.now_ms();
        shell.emit(out, Value::Date(shell.date_at(now - ms)));
    } else {
        shell.emit(out, Value::Span(ms as f64 / 1000.0));
    }
    Ok(())
}

/// `truncate paths`: empties files, as Clear-Content does; a path that isn't there fails.
pub fn truncate(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let mut missing = None;
    for value in call.args.into_iter().flat_map(Value::into_items) {
        let path = path_of(shell, &value)?;
        if path.is_dir() {
            missing = Some(format!("Unable to clear content of '{}' because it is a folder.", crate::value::path_text(&path)));
            continue;
        }
        if !path.exists() {
            missing = Some(format!("Cannot find path '{}' because it does not exist.", crate::value::path_text(&path)));
            continue;
        }
        std::fs::write(&path, b"").or_else(|e| failed("truncate", format!("{}: {e}", value.to_text())))?;
    }
    match missing {
        Some(message) => failed("truncate", message),
        None => Ok(()),
    }
}

/// `unblock paths`: marks files downloaded from the internet as safe to open, as Unblock-File does: the
/// Zone.Identifier stream Windows keeps taken away, or macOS's quarantine. Linux keeps no such mark, and
/// PowerShell's Unblock-File refuses there.
pub fn unblock(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let os = shell.system.os();
    if os == "linux" {
        return failed("unblock", "The cmdlet does not support Linux.");
    }
    for value in call.args.into_iter().flat_map(Value::into_items) {
        let path = path_of(shell, &value)?;
        if !path.exists() {
            return failed("unblock", format!("Cannot find path '{}' because it does not exist.", crate::value::path_text(&path)));
        }
        remove_mark(&path).or_else(|e| failed("unblock", format!("{}: {e}", value.to_text())))?;
    }
    Ok(())
}

#[cfg(windows)]
fn remove_mark(path: &std::path::Path) -> std::io::Result<()> {
    let mut stream = path.as_os_str().to_os_string();
    stream.push(":Zone.Identifier");
    match std::fs::remove_file(&stream) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(target_os = "macos")]
fn remove_mark(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::raw::{c_char, c_int};
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn removexattr(path: *const c_char, name: *const c_char, options: c_int) -> c_int;
    }
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
    // SAFETY: both are C strings that live past the call.
    if unsafe { removexattr(path.as_ptr(), c"com.apple.quarantine".as_ptr(), 0) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    // (ENOATTR: the file had no quarantine)
    if error.raw_os_error() == Some(93) { Ok(()) } else { Err(error) }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn remove_mark(_path: &std::path::Path) -> std::io::Result<()> {
    Ok(())
}

include!("portable_data.rs");

/// `verbs [--verb patterns] [--group names]`: PowerShell's approved verbs, as Get-Verb lists them.
pub fn verbs(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("verbs", call.args, &call.bare, &["verb=", "group="])?;
    let mut patterns: Vec<String> = args.value("verb").map(|v| v.clone().into_items().iter().map(Value::to_text).collect()).unwrap_or_default();
    patterns.extend(args.take_rest().into_iter().flat_map(Value::into_items).map(|v| v.to_text()));
    let groups: Vec<String> = args.value("group").map(|v| v.clone().into_items().iter().map(Value::to_text).collect()).unwrap_or_default();
    for (verb, prefix, group, description) in VERBS {
        if !patterns.is_empty() && !patterns.iter().any(|p| crate::glob::matches(p, verb, true)) {
            continue;
        }
        if !groups.is_empty() && !groups.iter().any(|g| g.eq_ignore_ascii_case(group)) {
            continue;
        }
        let mut map = Map::new();
        map.insert("Verb", Value::from(*verb));
        map.insert("AliasPrefix", Value::from(*prefix));
        map.insert("Group", Value::from(*group));
        map.insert("Description", Value::from(*description));
        shell.emit(out, Value::map(map));
    }
    Ok(())
}

/// An alias: its name, the command it names and its options (None, ReadOnly, AllScope).
type Alias = (String, String, String);

/// An alias's object, as Get-Alias gives it.
fn alias_object((name, definition, options): &Alias) -> Value {
    let mut map = Map::new();
    map.insert("CommandType", Value::from("Alias"));
    map.insert("Name", Value::from(name.as_str()));
    map.insert("Definition", Value::from(definition.as_str()));
    map.insert("DisplayName", Value::Str(format!("{name} -> {definition}")));
    map.insert("Options", Value::from(options.as_str()));
    map.insert("ToString", Value::from(name.as_str()));
    Value::map(map)
}

/// Every alias: PowerShell's own, then the script's (which may replace one of PowerShell's, or take it away by
/// naming nothing), in order of their names.
fn all_aliases(shell: &Shell) -> Vec<Alias> {
    let mut all: Vec<Alias> = ALIASES
        .iter()
        .filter(|(n, _, _)| !shell.ps_aliases.iter().any(|(m, _, _)| m.eq_ignore_ascii_case(n)))
        .map(|(n, d, o)| (n.to_string(), d.to_string(), o.to_string()))
        .collect();
    all.extend(shell.ps_aliases.iter().filter(|(_, d, _)| !d.is_empty()).cloned());
    all.sort_by_key(|(n, _, _)| n.to_lowercase());
    all
}

fn find_alias(shell: &Shell, name: &str) -> Option<Alias> {
    all_aliases(shell).into_iter().find(|(a, _, _)| a.eq_ignore_ascii_case(name))
}

fn no_alias(name: &str) -> String {
    format!("This command cannot find a matching alias because an alias with the name '{name}' does not exist.")
}

/// Makes an alias, as Set-Alias does: a read-only one is changed only when forced, and one in every scope stays so.
fn put_alias(shell: &mut Shell, name: &str, definition: &str, options: &str, force: bool) -> Res<Alias> {
    let options = options.to_string();
    if let Some((_, _, had)) = find_alias(shell, name) {
        if had.contains("ReadOnly") && !force {
            return failed("ps-alias", format!("Alias is not writeable because alias {name} is read-only or constant and cannot be written to."));
        }
        if had.contains("AllScope") && !options.contains("AllScope") {
            return failed("ps-alias", format!("The AllScope option cannot be removed from the alias '{name}'."));
        }
    }
    shell.ps_aliases.retain(|(a, _, _)| !a.eq_ignore_ascii_case(name));
    let alias = (name.to_string(), definition.to_string(), options);
    shell.ps_aliases.push(alias.clone());
    Ok(alias)
}

/// Text as UTF-16 with its byte order mark, as Export-Alias writes its file.
fn utf16_file(text: &str, bom: bool) -> Vec<u8> {
    let mut bytes = if bom { vec![0xff, 0xfe] } else { Vec::new() };
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

/// A file's text in UTF-16 (with its byte order mark) or UTF-8 (its mark left out).
pub(super) fn read_text_file(bytes: &[u8]) -> String {
    match bytes {
        [0xff, 0xfe, rest @ ..] => String::from_utf16_lossy(&rest.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()),
        [0xfe, 0xff, rest @ ..] => String::from_utf16_lossy(&rest.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect::<Vec<_>>()),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// `ps-alias get|set|new|remove|export|import ...`: PowerShell's aliases: Get-Alias (by names or --definition, with
/// wildcards), Set- and New-Alias (--option ReadOnly or AllScope), Remove-Alias, Export-Alias (CSV, or a script
/// with --as-script) and Import-Alias.
pub fn ps_alias(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("ps-alias", call.args, &call.bare, &["definition=", "exclude=", "passthru", "force", "as-script", "a|append", "name=", "option="])?;
    let mut rest = args.take_rest().into_iter();
    let action = rest.next().map(|a| a.to_text()).unwrap_or_default();
    let texts = |v: Option<&Value>| -> Vec<String> { v.map(|v| v.clone().into_items().iter().map(Value::to_text).collect()).unwrap_or_default() };
    let force = args.has("force");
    match action.as_str() {
        "get" => {
            let names: Vec<String> = rest.flat_map(Value::into_items).map(|n| n.to_text()).collect();
            let definitions = texts(args.value("definition"));
            // (PowerShell leaves out the names -Exclude matches only when choosing by name)
            let excluded = if definitions.is_empty() { texts(args.value("exclude")) } else { Vec::new() };
            let all = all_aliases(shell);
            for alias in &all {
                let (name, definition, _) = alias;
                let named = names.is_empty() || names.iter().any(|p| crate::glob::matches(p, name, true));
                let defined = definitions.is_empty() || definitions.iter().any(|p| crate::glob::matches(p, definition, true));
                if named && defined && !excluded.iter().any(|p| crate::glob::matches(p, name, true)) {
                    shell.emit(out, alias_object(alias));
                }
            }
            match names.iter().find(|n| !crate::glob::is_pattern(n) && !all.iter().any(|(a, _, _)| a.eq_ignore_ascii_case(n))) {
                Some(name) => failed("ps-alias", no_alias(name)),
                None => Ok(()),
            }
        }
        "set" | "new" => {
            let (Some(name), Some(definition)) = (rest.next().map(|v| v.to_text()), rest.next().map(|v| v.to_text())) else {
                return failed("ps-alias", "needs an alias's name and the command it names");
            };
            if action == "new" && !force && find_alias(shell, &name).is_some() {
                return failed("ps-alias", format!("The alias is not allowed, because an alias with the name '{name}' already exists."));
            }
            let options = args.text("option").unwrap_or_else(|| "None".into());
            let alias = put_alias(shell, &name, &definition, &options, force)?;
            if args.has("passthru") {
                shell.emit(out, alias_object(&alias));
            }
            Ok(())
        }
        "remove" => {
            for name in rest.flat_map(Value::into_items).map(|n| n.to_text()) {
                let Some((_, _, options)) = find_alias(shell, &name) else { return failed("ps-alias", no_alias(&name)) };
                if options.contains("ReadOnly") && !force {
                    return failed("ps-alias", format!("Alias was not removed because alias {name} is constant or read-only."));
                }
                shell.ps_aliases.retain(|(a, _, _)| !a.eq_ignore_ascii_case(&name));
                // (One of PowerShell's own is taken away by marking it as naming nothing)
                if ALIASES.iter().any(|(a, _, _)| a.eq_ignore_ascii_case(&name)) {
                    shell.ps_aliases.push((name.clone(), String::new(), String::new()));
                }
            }
            Ok(())
        }
        "export" => {
            let Some(file) = rest.next() else { return failed("ps-alias", "export needs a file") };
            let names = texts(args.value("name"));
            let user = shell.env_var("USER").or_else(|| shell.env_var("USERNAME")).unwrap_or_default().to_string();
            let computer = shell.system.host_name().unwrap_or_default();
            let mut text = format!("# Alias File\n# Exported by : {user}\n# Date/Time : {}\n# Computer : {computer}\n", crate::ps_format::long_date(&shell.now(), shell.system.os() == "windows"));
            for (name, definition, options) in all_aliases(shell) {
                if !names.is_empty() && !names.iter().any(|p| crate::glob::matches(p, &name, true)) {
                    continue;
                }
                if args.has("as-script") {
                    text.push_str(&format!("set-alias -Name:\"{name}\" -Value:\"{definition}\" -Description:\"\" -Option:\"{options}\"\n"));
                } else {
                    text.push_str(&format!("\"{name}\",\"{definition}\",\"\",\"{options}\"\n"));
                }
            }
            let path = path_of(shell, &file)?;
            // (In UTF-16, as PowerShell writes it; added to a file with no second byte order mark)
            let written = if args.has("append") && path.exists() { super::fs::append(&path, &utf16_file(&text, false)) } else { super::fs::write_whole(&path, &utf16_file(&text, true)) };
            written.or_else(|e| failed("ps-alias", format!("{}: {e}", file.to_text())))
        }
        "import" => {
            let Some(file) = rest.next() else { return failed("ps-alias", "import needs a file") };
            let path = path_of(shell, &file)?;
            let bytes = std::fs::read(&path).or_else(|_| failed("ps-alias", format!("Cannot find path '{}' because it does not exist.", crate::value::path_text(&path))))?;
            for line in read_text_file(&bytes).lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                let fields: Vec<String> = line.split(',').map(|f| f.trim().trim_matches('"').to_string()).collect();
                let [name, definition, _, options, ..] = fields.as_slice() else { continue };
                if !force && find_alias(shell, name).is_some() {
                    return failed("ps-alias", format!("Alias not allowed because an alias with the name '{name}' already exists."));
                }
                put_alias(shell, name, definition, options, force)?;
            }
            Ok(())
        }
        other => failed("ps-alias", format!("no action '{other}' (get, set, new, remove, export or import)")),
    }
}

thread_local! {
    /// The window's title a script set, as `$Host.UI.RawUI.WindowTitle` gives it back
    static WINDOW_TITLE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// `ps-host [--title text] [--read-key]`: PowerShell's host, as Get-Host and `$Host` give it: the console's, its
/// window's size the terminal's; --title sets its window's
/// title (written to the terminal when the output is one, as `$Host.UI.RawUI.WindowTitle = ` does), --read-key waits
/// for a key and gives it, as `$Host.UI.RawUI.ReadKey()` does, failing as it does with no terminal to read.
pub fn ps_host(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("ps-host", call.args, &call.bare, &["title=", "read-key"])?;
    if let Some(title) = args.text("title") {
        use std::io::IsTerminal;
        if std::io::stdout().is_terminal() && matches!(shell.stdout, crate::shell::Term::Process) {
            shell.write_out(&format!("\x1b]0;{}\x07", title.replace(['\x07', '\x1b'], "")));
        }
        WINDOW_TITLE.with(|t| *t.borrow_mut() = Some(title));
        return Ok(());
    }
    if args.has("read-key") {
        use std::io::{IsTerminal, Read};
        if !shell.stdin || !std::io::stdin().is_terminal() {
            return Err(Flow::Error("Exception calling \"ReadKey\" with \"1\" argument(s): \"Cannot read keys when either application does not have a console or when console input has been redirected. Try Console.Read.\"".into()));
        }
        let raw = crate::term::raw();
        let mut byte = [0u8; 1];
        let read = std::io::stdin().read(&mut byte);
        drop(raw);
        let c = if matches!(read, Ok(1)) { byte[0] as char } else { '\0' };
        let mut key = Map::new();
        key.insert("VirtualKeyCode", Value::Int(c.to_ascii_uppercase() as i64));
        key.insert("Character", Value::Str(c.to_string()));
        key.insert("ControlKeyState", Value::from("0"));
        key.insert("KeyDown", Value::Bool(true));
        shell.emit(out, Value::map(key));
        return Ok(());
    }
    static INSTANCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let instance = INSTANCE.get_or_init(|| {
        let mut bytes = [0u8; 16];
        if secure_bytes(&mut bytes).is_err() {
            bytes[..8].copy_from_slice(&super::data::next_random().to_le_bytes());
            bytes[8..].copy_from_slice(&super::data::next_random().to_le_bytes());
        }
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let hex = crate::hash::hex(&bytes, false);
        format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
    });
    let size = |width: usize, height: usize| {
        let mut map = Map::new();
        map.insert("Width", Value::Int(width as i64));
        map.insert("Height", Value::Int(height as i64));
        Value::map(map)
    };
    let width = crate::term::width();
    let mut raw = Map::new();
    raw.insert("ForegroundColor", Value::from("Gray"));
    raw.insert("BackgroundColor", Value::from("Black"));
    raw.insert("BufferSize", size(width, 9001));
    raw.insert("WindowSize", size(width, 50));
    raw.insert("MaxWindowSize", size(width, 50));
    raw.insert("WindowTitle", Value::Str(WINDOW_TITLE.with(|t| t.borrow().clone()).unwrap_or_else(|| "Proxy Terminal".into())));
    let mut ui = Map::new();
    ui.insert("RawUI", Value::map(raw));
    ui.insert("SupportsVirtualTerminal", Value::Bool(true));
    ui.insert("ToString", Value::from("System.Management.Automation.Internal.Host.InternalHostUserInterface"));
    let mut host = Map::new();
    host.insert("Name", Value::from("ConsoleHost"));
    host.insert("Version", Value::Version(vec![7, 5, 0]));
    host.insert("InstanceId", Value::Str(instance.clone()));
    host.insert("UI", Value::map(ui));
    let culture = || {
        let mut map = Map::new();
        map.insert("LCID", Value::Int(1033));
        map.insert("Name", Value::from("en-US"));
        map.insert("DisplayName", Value::from("English (United States)"));
        map.insert("ToString", Value::from("en-US"));
        map.insert("PSView", Value::list(vec![Value::Int(16), Value::Int(16)]));
        Value::map(map)
    };
    host.insert("CurrentCulture", culture());
    host.insert("CurrentUICulture", culture());
    host.insert("PrivateData", Value::from("Microsoft.PowerShell.ConsoleHost+ConsoleColorProxy"));
    host.insert("DebuggerEnabled", Value::Bool(true));
    host.insert("IsRunspacePushed", Value::Bool(false));
    host.insert("Runspace", Value::from("System.Management.Automation.Runspaces.LocalRunspace"));
    host.insert("ToString", Value::from("System.Management.Automation.Internal.Host.InternalHost"));
    shell.emit(out, Value::map(host));
    Ok(())
}

/// The bytes Format-Hex shows of a value, and its label: text in an encoding, whole numbers and doubles as .NET
/// keeps them, lists of bytes as they are.
fn hex_bytes(value: &Value, encoding: &str) -> Result<(Vec<u8>, &'static str), String> {
    Ok(match value {
        Value::Str(text) => (
            match encoding.to_lowercase().as_str() {
                "utf8" | "utf-8" | "utf8nobom" | "default" | "" => text.as_bytes().to_vec(),
                "ascii" => text.chars().map(|c| if c.is_ascii() { c as u8 } else { b'?' }).collect(),
                "unicode" | "utf16" | "utf-16" => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
                "bigendianunicode" => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
                "utf32" | "utf-32" => text.chars().flat_map(|c| (c as u32).to_le_bytes()).collect(),
                other => return Err(format!("no encoding '{other}' (UTF8, ASCII, Unicode, BigEndianUnicode or UTF32)")),
            },
            "String (System.String)",
        ),
        Value::Int(n) if i32::try_from(*n).is_ok() => ((*n as i32).to_le_bytes().to_vec(), "Int32 (System.Int32)"),
        Value::Int(n) => (n.to_le_bytes().to_vec(), "Int64 (System.Int64)"),
        Value::Float(f) => (f.to_le_bytes().to_vec(), "Double (System.Double)"),
        Value::List(items) if items.borrow().iter().all(|i| matches!(i, Value::Int(0..=255))) => (items.borrow().iter().filter_map(Value::as_int).map(|b| b as u8).collect(), "Byte[] (System.Byte[])"),
        Value::List(_) => return Err("Cannot convert input of type 'System.Object[]' to hexadecimal. To view the hexadecimal formatting of its string representation, pipe it to the Out-String cmdlet before piping it to Format-Hex.".into()),
        other => return Err(format!("Cannot convert input of type '{}' to hexadecimal.", other.type_name())),
    })
}

/// A byte as Format-Hex's Ascii column shows it: printable ones as Latin-1, zero as a space, controls as `�`.
fn hex_char(b: u8) -> char {
    match b {
        0 => ' ',
        1..=31 | 127..=159 => '\u{fffd}',
        _ => b as char,
    }
}

/// `hex [--path] [--encoding e] [--count n] [--offset n] [values]`: values' bytes (or files', with --path) in rows of
/// 16, as Format-Hex shows them: Offset, Bytes, Ascii and Label.
pub fn hex(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("hex", call.args, &call.bare, &["path", "e|encoding=", "count=", "offset="])?;
    let encoding = args.text("encoding").unwrap_or_default();
    let skip = args.number("hex", "offset")?.unwrap_or(0).max(0) as usize;
    let count = args.number("hex", "count")?.map(|n| n.max(0) as usize);
    let values = match call.input {
        Some(items) if args.rest.is_empty() => items,
        _ => args.take_rest(),
    };
    for value in values {
        let (bytes, label, path) = if args.has("path") {
            let path = path_of(shell, &value)?;
            let bytes = std::fs::read(&path).or_else(|_| failed("hex", format!("Cannot find path '{}' because it does not exist.", crate::value::path_text(&path))))?;
            let shown = crate::value::path_text(&path);
            (bytes, shown.clone(), shown)
        } else {
            let (bytes, kind) = hex_bytes(&value, &encoding).map_err(|e| Flow::Fail(format!("hex: {e}")))?;
            // (PowerShell names the object by its hash code, a number of its own)
            (bytes, format!("{kind} <{:08X}>", super::data::next_random() as u32), String::new())
        };
        let end = count.map(|c| skip.saturating_add(c).min(bytes.len())).unwrap_or(bytes.len());
        let shown = bytes.get(skip.min(bytes.len())..end).unwrap_or_default();
        for (i, row) in shown.chunks(16).enumerate() {
            // (Rows are numbered from the first byte shown, as PowerShell numbers them)
            let offset = (i * 16) as i64;
            let mut map = Map::new();
            map.insert("Offset", Value::Int(offset));
            map.insert("Offset64", Value::Int(offset));
            map.insert("HexOffset", Value::Str(format!("{offset:016X}")));
            map.insert("Bytes", Value::list(row.iter().map(|b| Value::Int(i64::from(*b))).collect()));
            map.insert("HexBytes", Value::Str(row.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")));
            map.insert("Ascii", Value::Str(row.iter().map(|b| hex_char(*b)).collect()));
            map.insert("Label", Value::Str(label.clone()));
            map.insert("Path", Value::Str(path.clone()));
            map.insert("PSView", Value::from("hex"));
            shell.emit(out, Value::map(map));
        }
    }
    Ok(())
}

/// A PowerShell data file's value: its literals (text, numbers, true, false, null), lists and hashtables only.
fn data_value(expr: &crate::translate::powershell::Expr) -> Option<Value> {
    use crate::translate::powershell::{Expr, StrPart, Value as PsValue};
    let chain_value = |value: &PsValue| match value {
        PsValue::Chain(chain) if chain.rest.is_empty() && chain.first.elements.len() == 1 => match &chain.first.elements[0] {
            crate::translate::powershell::Element::Expr(e, redirects) if redirects.is_empty() => data_value(e),
            _ => None,
        },
        _ => None,
    };
    Some(match expr {
        Expr::Int(n) => Value::Int(*n),
        Expr::Float(f) => Value::Float(*f),
        Expr::Str { parts, .. } => {
            let mut text = String::new();
            for part in parts {
                match part {
                    StrPart::Text(t) => text.push_str(t),
                    _ => return None,
                }
            }
            Value::Str(text)
        }
        Expr::Var(v) if v.scope.is_none() => match v.name.to_lowercase().as_str() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "null" => Value::Null,
            _ => return None,
        },
        Expr::Unary(op, inner) if op == "-" => match data_value(inner)? {
            Value::Int(n) => Value::Int(-n),
            Value::Float(f) => Value::Float(-f),
            _ => return None,
        },
        Expr::Array(items) => Value::list(items.iter().map(data_value).collect::<Option<_>>()?),
        Expr::SubArray(block) => {
            let mut items = Vec::new();
            for stmt in &block.stmts {
                match &stmt.kind {
                    crate::translate::powershell::K::Chain(chain) => match chain_value(&PsValue::Chain(chain.clone()))? {
                        Value::List(list) => items.extend(crate::value::owned(list)),
                        one => items.push(one),
                    },
                    crate::translate::powershell::K::Comment(_) => {}
                    _ => return None,
                }
            }
            Value::list(items)
        }
        Expr::Paren(inner) => chain_value(inner)?,
        Expr::Hash { entries, .. } => {
            let mut map = Map::table();
            for (key, value) in entries {
                let key = match key {
                    Expr::Bare(_) | Expr::Str { .. } | Expr::Int(_) => data_value(key)?.to_text(),
                    _ => return None,
                };
                let value = match chain_value(value) {
                    Some(v) => v,
                    None => match value {
                        PsValue::Chain(_) => return None,
                        PsValue::Stmt(_) => return None,
                    },
                };
                map.insert(key, value);
            }
            Value::map(map)
        }
        Expr::Bare(parts) if parts.iter().all(|p| matches!(p, StrPart::Text(_))) => {
            Value::Str(parts.iter().map(|p| if let StrPart::Text(t) = p { t.as_str() } else { "" }).collect())
        }
        _ => return None,
    })
}

/// A PowerShell data file's text read as its hashtable, or why it can't be.
fn read_data(text: &str, shown: &str) -> Result<Value, String> {
    let not_data = || format!("The file '{shown}' could not be parsed as a PowerShell Data File.");
    let block = crate::translate::powershell::parse(text).map_err(|_| not_data())?;
    let mut statements = block.stmts.iter().filter(|s| !matches!(s.kind, crate::translate::powershell::K::Comment(_)));
    let (Some(first), None) = (statements.next(), statements.next()) else { return Err(not_data()) };
    let crate::translate::powershell::K::Chain(chain) = &first.kind else { return Err(not_data()) };
    let expr = match (chain.rest.is_empty(), chain.first.elements.as_slice()) {
        (true, [crate::translate::powershell::Element::Expr(e, r)]) if r.is_empty() => e,
        _ => return Err(not_data()),
    };
    if !matches!(expr, crate::translate::powershell::Expr::Hash { .. }) {
        return Err(not_data());
    }
    data_value(expr).ok_or_else(|| format!("Cannot generate a PowerShell object for a ScriptBlock evaluating dynamic expressions. Dynamic expression: {}.", text.trim()))
}

/// `from-psd1 [--path file] [--localized --dir folder --file name --culture name] [text]`: a PowerShell data file's
/// hashtable, as Import-PowerShellDataFile reads it (literals, lists and hashtables, nothing run); with --localized
/// the file for a culture, as Import-LocalizedData finds it (`dir/en-US/name.psd1`, `dir/en/name.psd1`, then
/// `dir/name.psd1`).
pub fn from_psd1(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("from-psd1", call.args, &call.bare, &["path", "localized", "dir=", "file=", "culture="])?;
    let rest = args.take_rest();
    if args.has("localized") {
        let dir = match args.value("dir") {
            Some(d) => path_of(shell, d)?,
            None => shell.cwd.clone(),
        };
        let Some(file) = args.text("file") else { return failed("from-psd1", "--localized needs --file") };
        let file = if file.to_lowercase().ends_with(".psd1") { file } else { format!("{file}.psd1") };
        let culture = args.text("culture").unwrap_or_else(|| "en-US".into());
        let mut tries = vec![dir.join(&culture).join(&file)];
        if let Some((language, _)) = culture.split_once('-') {
            tries.push(dir.join(language).join(&file));
        }
        tries.push(dir.join(&file));
        let Some(found) = tries.into_iter().find(|p| p.is_file()) else {
            return failed(
                "from-psd1",
                format!("Cannot find the PowerShell data file '{file}' in directory '{}', or in any parent culture directories.", crate::value::path_text(&dir.join(&culture))),
            );
        };
        let text = std::fs::read_to_string(&found).or_else(|e| failed("from-psd1", format!("{}: {e}", found.display())))?;
        let value = read_data(&text, &crate::value::path_text(&found)).map_err(|e| Flow::Fail(format!("from-psd1: {e}")))?;
        shell.emit(out, value);
        return Ok(());
    }
    for value in subjects(call.input, rest) {
        let (text, shown) = if args.has("path") {
            let path = path_of(shell, &value)?;
            match std::fs::read_to_string(&path) {
                Ok(text) => (text, crate::value::path_text(&path)),
                Err(_) => return failed("from-psd1", format!("Cannot find path '{}' because it does not exist.", value.to_text())),
            }
        } else {
            (value.to_text(), String::from("text"))
        };
        let read = read_data(&text, &shown).map_err(|e| Flow::Fail(format!("from-psd1: {e}")))?;
        shell.emit(out, read);
    }
    Ok(())
}

/// A file's last change as local seconds since 1970, as a zip keeps it.
fn local_modified(shell: &Shell, path: &std::path::Path) -> i64 {
    let secs = std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    secs + i64::from(shell.system.local_offset(secs)) * 60
}

/// A folder's files and empty folders as zip entries under `prefix`: the empty folders first, then the files, each
/// folder's own before those of the folders in it, as Compress-Archive adds them.
fn folder_entries(shell: &Shell, dir: &std::path::Path, prefix: &str, empty: &mut Vec<super::zip::Entry>, files: &mut Vec<super::zip::Entry>) -> std::io::Result<()> {
    let mut children: Vec<std::fs::DirEntry> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    children.sort_by_key(|c| c.file_name().to_string_lossy().to_lowercase());
    let mut folders = Vec::new();
    for child in children {
        let name = format!("{prefix}{}", child.file_name().to_string_lossy());
        if child.path().is_dir() {
            folders.push((child.path(), name));
        } else {
            files.push(super::zip::Entry { data: std::fs::read(child.path())?, modified: local_modified(shell, &child.path()), name });
        }
    }
    for (path, name) in folders {
        if std::fs::read_dir(&path)?.next().is_none() {
            empty.push(super::zip::Entry { name: format!("{name}/"), data: Vec::new(), modified: local_modified(shell, &path) });
        } else {
            folder_entries(shell, &path, &format!("{name}/"), empty, files)?;
        }
    }
    Ok(())
}

fn not_a_path(text: &str) -> String {
    format!("The path '{text}' either does not exist or is not a valid file system path.")
}

/// `zip [--update] [--force] [--store] [--passthru] archive paths`: files and folders (or those piped) put in a zip
/// archive, as Compress-Archive makes one (a folder as its name and what's in it; `.zip` added to a name without it).
pub fn zip(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("zip", call.args, &call.bare, &["update", "force", "store", "passthru"])?;
    let mut rest = args.take_rest().into_iter();
    let Some(archive) = rest.next() else { return failed("zip", "needs the archive to make") };
    let mut sources: Vec<Value> = rest.flat_map(Value::into_items).collect();
    sources.extend(call.input.unwrap_or_default().into_iter().flat_map(Value::into_items));
    let mut path = path_of(shell, &archive)?;
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        let mut name = path.as_os_str().to_os_string();
        name.push(".zip");
        path = name.into();
    }
    let shown = crate::value::path_text(&path);
    if path.exists() && !args.has("update") && !args.has("force") {
        return failed(
            "zip",
            format!("The archive file {shown} already exists. Use the -Update parameter to update the existing archive file or use the -Force parameter to overwrite the existing archive file."),
        );
    }
    // (Folders first, then files, as Compress-Archive takes them)
    let mut resolved = Vec::new();
    for source in &sources {
        let at = path_of(shell, source)?;
        if !at.exists() {
            return failed("zip", not_a_path(&source.to_text()));
        }
        resolved.push(at);
    }
    resolved.sort_by_key(|p| !p.is_dir());
    let (mut empty, mut files) = (Vec::new(), Vec::new());
    for at in &resolved {
        let name = at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let read = if at.is_dir() {
            folder_entries(shell, at, &format!("{name}/"), &mut empty, &mut files)
        } else {
            std::fs::read(at).map(|data| files.push(super::zip::Entry { name, data, modified: local_modified(shell, at) }))
        };
        read.or_else(|e| failed("zip", format!("{}: {e}", at.display())))?;
    }
    let mut entries = if args.has("update") && path.exists() {
        let bytes = std::fs::read(&path).or_else(|e| failed("zip", format!("{shown}: {e}")))?;
        super::zip::read(&bytes).map_err(|e| Flow::Fail(format!("zip: {shown} can't be read: {e}")))?
    } else {
        Vec::new()
    };
    for entry in empty.into_iter().chain(files) {
        match entries.iter_mut().find(|e| e.name == entry.name) {
            Some(had) => *had = entry,
            None => entries.push(entry),
        }
    }
    if entries.is_empty() {
        return failed("zip", "There are no files or folders to put in the archive.");
    }
    let zipped = super::zip::write(&entries, args.has("store")).map_err(|e| Flow::Fail(format!("zip: {shown}: {e}")))?;
    super::fs::write_whole(&path, &zipped).or_else(|e| failed("zip", format!("{shown}: {e}")))?;
    if args.has("passthru") {
        let file = crate::value::FileInfo::read(&path, path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).or_else(|e| failed("zip", e))?;
        shell.emit(out, Value::File(std::rc::Rc::new(file)));
    }
    Ok(())
}

/// `unzip [--force] [--passthru] archive [folder]`: a zip archive's files written out in a folder (by default one
/// named as the archive, here), as Expand-Archive writes them; a file already there is kept unless --force.
pub fn unzip(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("unzip", call.args, &call.bare, &["force", "passthru"])?;
    let mut rest = args.take_rest().into_iter();
    let Some(archive) = rest.next() else { return failed("unzip", "needs the archive to read") };
    let path = path_of(shell, &archive)?;
    if !path.is_file() {
        return failed("unzip", not_a_path(&archive.to_text()));
    }
    let shown = crate::value::path_text(&path);
    let dest = match rest.next() {
        Some(d) => path_of(shell, &d)?,
        None => shell.cwd.join(path.file_stem().unwrap_or_default()),
    };
    let bytes = std::fs::read(&path).or_else(|e| failed("unzip", format!("{shown}: {e}")))?;
    let entries = super::zip::list(&bytes).map_err(|e| Flow::Fail(format!("unzip: {shown} can't be read: {e}")))?;
    // (Every file's name checked before any is written: none outside the folder, none there already unless forced)
    let mut targets = Vec::new();
    for entry in &entries {
        let parts: Vec<&str> = entry.name.split('/').filter(|p| !p.is_empty()).collect();
        if parts.iter().any(|p| *p == ".." || p.contains(':')) || entry.name.starts_with('/') {
            return failed("unzip", format!("The archive entry '{}' would be extracted outside the destination folder.", entry.name));
        }
        let target = parts.iter().fold(dest.clone(), |p, part| p.join(part));
        let folder = entry.name.ends_with('/');
        if !folder && target.exists() && !args.has("force") {
            let t = crate::value::path_text(&target);
            return failed(
                "unzip",
                format!("Failed to create file '{t}' while expanding the archive file '{shown}' contents as the file '{t}' already exists. Use the -Force parameter if you want to overwrite the existing directory '{t}' contents when expanding the archive file."),
            );
        }
        targets.push((target, folder));
    }
    let emit_path = |shell: &mut Shell, out: &mut Out, p: &std::path::Path| -> Res<()> {
        let file = crate::value::FileInfo::read(p, p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).or_else(|e| failed("unzip", e))?;
        shell.emit(out, Value::File(std::rc::Rc::new(file)));
        Ok(())
    };
    std::fs::create_dir_all(&dest).or_else(|e| failed("unzip", format!("{}: {e}", dest.display())))?;
    for ((target, folder), entry) in targets.into_iter().zip(&entries) {
        // (The folders made on the way are put out, as Expand-Archive -PassThru puts them)
        let mut made = Vec::new();
        let mut at = target.parent().map(std::path::Path::to_path_buf);
        while let Some(dir) = at {
            if dir.starts_with(&dest) && dir != dest && !dir.exists() {
                made.push(dir.clone());
                at = dir.parent().map(std::path::Path::to_path_buf);
            } else {
                break;
            }
        }
        for dir in made.iter().rev() {
            std::fs::create_dir(dir).or_else(|e| failed("unzip", format!("{}: {e}", dir.display())))?;
            if args.has("passthru") {
                emit_path(shell, out, dir)?;
            }
        }
        if folder {
            std::fs::create_dir_all(&target).or_else(|e| failed("unzip", format!("{}: {e}", target.display())))?;
            continue;
        }
        // (Read a piece at a time into the file, no more than the size the archive gives it, so one that would unpack
        // to far more, a zip bomb, stops there and leaves nothing)
        let mut unpacked = None;
        let written = super::fs::write_whole_with(&target, &mut |file| {
            use std::io::Write;
            let result = super::zip::unpack(&bytes, entry, &mut |piece| file.write_all(piece).map_err(|e| e.to_string()));
            result.map_err(|e| {
                unpacked = Some(e.clone());
                std::io::Error::other(e)
            })
        });
        if let Some(damage) = unpacked {
            return failed("unzip", format!("{shown} can't be read: {damage}"));
        }
        written.or_else(|e| failed("unzip", format!("{}: {e}", target.display())))?;
        // (Its time as the archive keeps it, which is local)
        let utc = entry.modified - i64::from(shell.system.local_offset(entry.modified)) * 60;
        if let Ok(file) = std::fs::File::options().write(true).open(&target) {
            let _ = file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(utc.max(0) as u64));
        }
        if args.has("passthru") {
            emit_path(shell, out, &target)?;
        }
    }
    Ok(())
}

/// One ping's reply as the computer's `ping` program said it: the address it went to and how long it took (ms), or
/// none when no reply came.
fn ping_reply(os: &str, text: &str) -> (Option<String>, Option<i64>) {
    let first = text.lines().find(|l| l.starts_with("PING") || l.starts_with("Pinging")).unwrap_or_default();
    // (`PING host (address)`, `Pinging host [address]`, or `Pinging address` when given one)
    let address = if os == "windows" {
        first.split_once('[').and_then(|(_, r)| r.split_once(']')).map(|(a, _)| a.to_string()).or_else(|| first.split_whitespace().nth(1).map(str::to_string))
    } else {
        first.split_once('(').and_then(|(_, r)| r.split_once(')')).map(|(a, _)| a.to_string())
    };
    let latency = text.lines().find_map(|line| {
        let at = line.find("time=").map(|i| i + 5).or_else(|| line.find("time<").map(|i| i + 5))?;
        let number: String = line[at..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        // (`time<1ms`: under a millisecond)
        if line[..at].ends_with('<') { Some(0) } else { number.parse::<f64>().ok().map(|ms| ms.round() as i64) }
    });
    (address, latency)
}

/// `ping-host [--count n] [--timeout secs] [--delay secs] [--buffer n] [--ipv4] [--ipv6] [--quiet] [--tcp-port n] hosts`:
/// pings each host (through the computer's `ping`, as .NET does where it may not send pings itself), as
/// Test-Connection does: a row for each (Ping, Source, Address, Latency, BufferSize, Status), or with --quiet
/// whether any answered; with --tcp-port whether the port takes a connection.
pub fn ping_host(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("ping-host", call.args, &call.bare, &["count=", "timeout=", "delay=", "buffer=", "ipv4", "ipv6", "quiet", "tcp-port="])?;
    let hosts: Vec<String> = subjects(call.input, args.take_rest()).iter().map(Value::to_text).collect();
    if hosts.is_empty() {
        return failed("ping-host", "needs a host");
    }
    let timeout = args.number("ping-host", "timeout")?.unwrap_or(5).max(1);
    if let Some(port) = args.number("ping-host", "tcp-port")? {
        let port = u16::try_from(port).or_else(|_| failed("ping-host", format!("no port {port}")))?;
        for host in &hosts {
            let open = shell.system.tcp_connect(host, port, std::time::Duration::from_secs(timeout as u64)).is_ok();
            shell.emit(out, Value::Bool(open));
        }
        return Ok(());
    }
    let count = args.number("ping-host", "count")?.unwrap_or(4).max(1);
    let delay = args.number("ping-host", "delay")?.unwrap_or(1).max(0);
    let buffer = args.number("ping-host", "buffer")?.unwrap_or(32).max(0);
    let os = shell.system.os();
    let ping = super::machine::program(shell, "ping", "ping-host")?;
    let source = shell.system.host_name().or_else(|| shell.env_var("COMPUTERNAME").map(str::to_string)).unwrap_or_default();
    for host in &hosts {
        let mut answered = false;
        for n in 1..=count {
            // (Ctrl+C stops it between pings and while it waits, as Test-Connection stops)
            // (By the computer's clock, so a played one's waits take no time; a delay too long to count, which
            // overflowed the time it was added to, is the longest)
            let wait_until = shell.system.now_ms().saturating_add(if n > 1 { delay.saturating_mul(1000) } else { 0 });
            loop {
                shell.check_interrupt()?;
                let left = wait_until.saturating_sub(shell.system.now_ms());
                if left <= 0 {
                    break;
                }
                shell.system.sleep(std::time::Duration::from_millis(left.min(50) as u64));
            }
            let mut words: Vec<String> = match os {
                "windows" => vec!["-n".into(), "1".into(), "-w".into(), timeout.saturating_mul(1000).to_string(), "-l".into(), buffer.to_string()],
                "macos" => vec!["-c".into(), "1".into(), "-t".into(), timeout.to_string(), "-s".into(), buffer.to_string()],
                _ => vec!["-c".into(), "1".into(), "-W".into(), timeout.to_string(), "-s".into(), buffer.to_string()],
            };
            for (family, flag) in [("ipv4", "-4"), ("ipv6", "-6")] {
                if args.has(family) {
                    words.push(flag.to_string());
                }
            }
            words.push(host.clone());
            let (code, text, _) = super::machine::captured(shell, ping.clone(), words, None)?;
            let (address, latency) = ping_reply(os, &text);
            let ok = code == 0 && latency.is_some();
            answered |= ok;
            if args.has("quiet") {
                continue;
            }
            let mut map = Map::new();
            map.insert("Ping", Value::Int(n));
            map.insert("Source", Value::Str(source.clone()));
            map.insert("Destination", Value::Str(host.clone()));
            let address = address.unwrap_or_else(|| host.clone());
            map.insert("Address", Value::Str(address.clone()));
            map.insert("DisplayAddress", Value::Str(address));
            map.insert("Latency", Value::Int(if ok { latency.unwrap_or(0) } else { 0 }));
            map.insert("BufferSize", Value::Int(buffer));
            map.insert("Status", Value::from(if ok { "Success" } else { "TimedOut" }));
            map.insert("PSView", Value::from("ping"));
            shell.emit(out, Value::map(map));
        }
        if args.has("quiet") {
            shell.emit(out, Value::Bool(answered));
        }
    }
    Ok(())
}

/// Text with HTML's special characters written as entities, as .NET's WebUtility.HtmlEncode writes them.
fn html_text(text: &str) -> String {
    let mut encoded = String::new();
    for c in text.chars() {
        match c {
            '&' => encoded.push_str("&amp;"),
            '<' => encoded.push_str("&lt;"),
            '>' => encoded.push_str("&gt;"),
            '"' => encoded.push_str("&quot;"),
            '\'' => encoded.push_str("&#39;"),
            c => encoded.push(c),
        }
    }
    encoded
}

/// A value as a cell of ConvertTo-Html's table shows it: lists and maps by their .NET type's name.
fn html_cell(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::List(items) => items.borrow().type_name().into(),
        Value::Map(map) if map.borrow().get("ToString").is_none() && map.borrow().1.is_table() => map.borrow().1.type_name().into(),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        other => html_text(&other.to_text()),
    }
}

/// The properties ConvertTo-Html shows of a value: an object's fields, a hashtable's keys, text's Length.
fn html_fields(value: &Value) -> Vec<(String, Value)> {
    match value {
        Value::Map(map) => map.borrow().0.iter().filter(|(k, _)| !crate::ps_format::VIEW_KEYS.contains(&k.as_str())).cloned().collect(),
        Value::Str(text) => vec![("Length".into(), Value::Int(text.chars().count() as i64))],
        Value::File(_) => ["Name", "Length", "DirectoryName", "FullName", "Extension", "LastWriteTime"].iter().map(|n| (n.to_string(), value.field(n).unwrap_or(Value::Null))).collect(),
        _ => Vec::new(),
    }
}

/// `to-html [--fragment] [--list] [--property names] [--title t] [--head lines] [--body lines] [--pre lines] [--post
/// lines] [--css uri] [--charset c] [--meta map] [--transitional]`: the input as an HTML table (or list), each line
/// a text of its own, as ConvertTo-Html writes it.
pub fn to_html(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse(
        "to-html",
        call.args,
        &call.bare,
        &["fragment", "list", "property=", "title=", "head=", "body=", "pre=", "post=", "css=", "charset=", "meta=", "transitional"],
    )?;
    let items: Vec<Value> = match call.input {
        Some(items) => items,
        None => args.rest.clone(),
    };
    let texts = |key: &str| -> Vec<String> { args.value(key).map(|v| v.clone().into_items().iter().map(Value::to_text).collect()).unwrap_or_default() };
    let mut lines: Vec<String> = Vec::new();
    let fragment = args.has("fragment");
    if !fragment {
        let kind = if args.has("transitional") { ("Transitional", "transitional") } else { ("Strict", "strict") };
        lines.push(format!("<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 {}//EN\"  \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-{}.dtd\">", kind.0, kind.1));
        lines.push("<html xmlns=\"http://www.w3.org/1999/xhtml\">".into());
        lines.push("<head>".into());
        if let Some(charset) = args.text("charset") {
            lines.push(format!("<meta charset=\"{charset}\">"));
        }
        if let Some(Value::Map(meta)) = args.value("meta") {
            for (name, content) in &meta.borrow().0 {
                lines.push(format!("<meta name=\"{name}\" content=\"{}\">", content.to_text()));
            }
        }
        let head = texts("head");
        if head.is_empty() {
            lines.push(format!("<title>{}</title>", args.text("title").unwrap_or_else(|| "HTML TABLE".into())));
        } else {
            lines.extend(head);
        }
        if let Some(css) = args.text("css") {
            lines.push(format!("<link rel=\"stylesheet\" type=\"text/css\" href=\"{css}\" />"));
        }
        lines.push("</head><body>".into());
        lines.extend(texts("body"));
    }
    lines.extend(texts("pre"));
    lines.push("<table>".into());
    // (The first item's properties are every row's columns)
    let names: Vec<String> = match args.value("property") {
        Some(p) => p.clone().into_items().iter().map(Value::to_text).collect(),
        None => items.first().map(|i| html_fields(i).into_iter().map(|(n, _)| n).collect()).unwrap_or_default(),
    };
    let cell = |item: &Value, name: &str| html_fields(item).into_iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| html_cell(&v)).unwrap_or_default();
    if args.has("list") {
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                lines.push("<tr><td><hr></td></tr>".into());
            }
            for name in &names {
                lines.push(format!("<tr><td>{name}:</td><td>{}</td></tr>", cell(item, name)));
            }
        }
    } else if !names.is_empty() {
        lines.push(format!("<colgroup>{}</colgroup>", "<col/>".repeat(names.len())));
        lines.push(format!("<tr>{}</tr>", names.iter().map(|n| format!("<th>{n}</th>")).collect::<String>()));
        for item in &items {
            lines.push(format!("<tr>{}</tr>", names.iter().map(|n| format!("<td>{}</td>", cell(item, n))).collect::<String>()));
        }
    }
    lines.push("</table>".into());
    lines.extend(texts("post"));
    if !fragment {
        lines.push("</body></html>".into());
    }
    for line in lines {
        shell.emit(out, Value::Str(line));
    }
    Ok(())
}

/// A SecureString: its text kept out of sight, shown as its type's name, as PowerShell shows one.
fn secure_string(text: &str) -> Value {
    let mut map = Map::new();
    map.insert("Length", Value::Int(text.encode_utf16().count() as i64));
    map.insert("Secret", Value::Str(text.to_string()));
    map.insert("ToString", Value::from("System.Security.SecureString"));
    map.insert("PSView", Value::from("text"));
    Value::map(map)
}

/// A SecureString's text (or text given as one).
fn secret_of(value: &Value) -> String {
    match value {
        Value::Map(map) => map.borrow().get("Secret").map(Value::to_text).unwrap_or_default(),
        other => other.to_text(),
    }
}

/// A PSCredential: its UserName and Password (a SecureString), shown as PowerShell's table shows one.
fn credential_object(user: &str, password: Value) -> Value {
    let mut map = Map::new();
    map.insert("UserName", Value::from(user));
    map.insert("Password", password);
    map.insert("ToString", Value::from("System.Management.Automation.PSCredential"));
    map.insert("PSView", Value::list(vec![Value::Int(user.chars().count().max(8) as i64), Value::Int(-28)]));
    Value::map(map)
}

/// Text kept for this user alone, as Windows' DPAPI keeps it (the text in UTF-16, encrypted).
#[cfg(windows)]
fn protect(bytes: &[u8], undo: bool) -> std::io::Result<Vec<u8>> {
    #[repr(C)]
    struct Blob {
        size: u32,
        data: *mut u8,
    }
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(input: *const Blob, name: *const u16, entropy: *const Blob, reserved: *mut u8, prompt: *mut u8, flags: u32, output: *mut Blob) -> i32;
        fn CryptUnprotectData(input: *const Blob, name: *mut *mut u16, entropy: *const Blob, reserved: *mut u8, prompt: *mut u8, flags: u32, output: *mut Blob) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(memory: *mut u8) -> *mut u8;
    }
    let input = Blob { size: bytes.len() as u32, data: bytes.as_ptr() as *mut u8 };
    let mut output = Blob { size: 0, data: std::ptr::null_mut() };
    // SAFETY: the input blob points at the bytes for the call; the output blob is filled by the call and freed below.
    let done = unsafe {
        if undo {
            CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), 1, &mut output)
        } else {
            CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), 1, &mut output)
        }
    };
    if done == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the output blob holds `size` bytes, freed with LocalFree once copied.
    let kept = unsafe { std::slice::from_raw_parts(output.data, output.size as usize).to_vec() };
    // SAFETY: the memory came from the call above.
    unsafe { LocalFree(output.data) };
    Ok(kept)
}

/// (Only Windows has DPAPI: a played Windows elsewhere keeps the text as its UTF-16 bytes, as Linux and macOS do)
#[cfg(not(windows))]
fn protect(bytes: &[u8], _undo: bool) -> std::io::Result<Vec<u8>> {
    Ok(bytes.to_vec())
}

/// `secure new text | read encrypted | plain secure | save secure`: SecureStrings, as ConvertTo-SecureString
/// (-AsPlainText, or from ConvertFrom-SecureString's text) and ConvertFrom-SecureString (-AsPlainText, or encrypted
/// for this user: Windows' DPAPI, or its text's bytes in hex where there's none) make and read them.
pub fn secure(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("secure", call.args, &call.bare, &[])?;
    let mut rest = args.take_rest().into_iter();
    let action = rest.next().map(|a| a.to_text()).unwrap_or_default();
    let values = subjects(call.input, rest.collect());
    // (Windows' DPAPI on Windows alone, by the computer the shell runs on, not the one proxsh was built for:
    // 2026-12-10, a played Linux on Windows encrypted its text, where Linux keeps it as its bytes)
    let dpapi = shell.system.os() == "windows";
    for value in values {
        let made = match action.as_str() {
            "new" => secure_string(&value.to_text()),
            "plain" => Value::Str(secret_of(&value)),
            "save" => {
                let bytes: Vec<u8> = secret_of(&value).encode_utf16().flat_map(u16::to_le_bytes).collect();
                let kept = if dpapi { protect(&bytes, false).or_else(|e| failed("secure", e))? } else { bytes };
                Value::Str(kept.iter().map(|b| format!("{b:02x}")).collect())
            }
            "read" => {
                let text = value.to_text();
                let bytes: Option<Vec<u8>> = (text.len() % 2 == 0).then(|| (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2).unwrap_or("zz"), 16).ok()).collect()).flatten();
                let Some(bytes) = bytes else {
                    return failed("secure", "Input string was not in a correct format.");
                };
                let plain = if dpapi { protect(&bytes, true).or_else(|_| failed("secure", "Key not valid for use in specified state."))? } else { bytes };
                let units: Vec<u16> = plain.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                secure_string(&String::from_utf16_lossy(&units))
            }
            other => return failed("secure", format!("no action '{other}' (new, read, plain or save)")),
        };
        shell.emit(out, made);
    }
    Ok(())
}

/// `credential [--user name] [--message m] [--title t] | --network credential`: a PSCredential typed in, as
/// Get-Credential asks for one on the terminal; with --network, a credential's NetworkCredential (its password as
/// text).
pub fn credential(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("credential", call.args, &call.bare, &["user=", "message=", "title=", "network="])?;
    if let Some(given) = args.value("network") {
        let mut map = Map::new();
        map.insert("UserName", given.field("UserName").unwrap_or(Value::Null));
        map.insert("Password", Value::Str(given.field("Password").map(|p| secret_of(&p)).unwrap_or_default()));
        map.insert("Domain", Value::from(""));
        shell.emit(out, Value::map(map));
        return Ok(());
    }
    let read = |shell: &mut Shell, secret: bool| -> String {
        let raw = if secret { crate::term::no_echo() } else { None };
        let mut line = String::new();
        if shell.stdin {
            let _ = std::io::stdin().read_line(&mut line);
        }
        drop(raw);
        if secret {
            shell.write_out("\n");
        }
        line.trim_end_matches(['\r', '\n']).to_string()
    };
    let title = args.text("title").unwrap_or_else(|| "PowerShell credential request".into());
    let message = args.text("message").unwrap_or_else(|| "Enter your credentials.".into());
    shell.write_out(&format!("\n{title}\n{message}\n"));
    let user = match args.text("user") {
        Some(user) => user,
        None => {
            shell.write_out("User: ");
            read(shell, false)
        }
    };
    shell.write_out(&format!("Password for user {user}: "));
    let password = read(shell, true);
    shell.emit(out, credential_object(&user, secure_string(&password)));
    Ok(())
}

/// A time zone, as Get-TimeZone gives it.
fn zone_object(id: &str, iana: bool, display: &str, standard: &str, daylight: &str, base_minutes: i64, dst: bool) -> Value {
    let mut map = Map::new();
    map.insert("Id", Value::from(id));
    map.insert("HasIanaId", Value::Bool(iana));
    map.insert("DisplayName", Value::from(display));
    map.insert("StandardName", Value::from(standard));
    map.insert("DaylightName", Value::from(daylight));
    map.insert("BaseUtcOffset", Value::Span(base_minutes as f64 * 60.0));
    map.insert("SupportsDaylightSavingTime", Value::Bool(dst));
    map.insert("ToString", Value::from(display));
    Value::map(map)
}

/// Windows' time zones as its registry keeps them (`reg query ... /s`): each key's name, Display, Std and Dlt names,
/// and its TZI's bias and daylight saving.
fn windows_zones(text: &str) -> Vec<Value> {
    let mut zones = Vec::new();
    for block in text.split("HKEY_LOCAL_MACHINE").skip(1) {
        let Some(id) = block.lines().next().and_then(|l| l.trim().rsplit('\\').next()).filter(|i| !i.eq_ignore_ascii_case("Time Zones")) else { continue };
        let values = super::windows::reg_values(block);
        let value = |name: &str| values.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(name)).map(|(_, _, d)| d.clone()).unwrap_or_default();
        // (TZI: the bias in minutes west of UTC, then the standard and daylight biases and dates)
        let tzi: Vec<u8> = (0..value("TZI").len() / 2).filter_map(|i| u8::from_str_radix(&value("TZI")[i * 2..i * 2 + 2], 16).ok()).collect();
        let bias = tzi.get(..4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0);
        let dst = tzi.get(14..16).is_some_and(|m| m != [0, 0]);
        zones.push(zone_object(id.trim(), false, &value("Display"), &value("Std"), &value("Dlt"), -i64::from(bias), dst));
    }
    zones
}

/// `timezone [--id ids] [--name patterns] [--list]`: the computer's time zone (or those named by id, or whose
/// standard names match, or all), as Get-TimeZone gives them.
pub fn timezone(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("timezone", call.args, &call.bare, &["id=", "name=", "list"])?;
    let texts = |key: &str| -> Vec<String> { args.value(key).map(|v| v.clone().into_items().iter().map(Value::to_text).collect()).unwrap_or_default() };
    let all: Vec<Value> = if shell.system.os() == "windows" {
        let (_, text, _) = super::windows::windows_program(shell, "timezone", "reg", vec!["query".into(), "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Time Zones".into(), "/s".into()])?;
        windows_zones(&text)
    } else {
        TIME_ZONES.iter().map(|(id, display, standard, daylight, base, dst)| zone_object(id, true, display, standard, daylight, i64::from(*base), *dst)).collect()
    };
    let id_of = |zone: &Value| zone.field("Id").map(|v| v.to_text()).unwrap_or_default();
    // (Windows' names are found ignoring case, ICU's as they are written)
    let windows = shell.system.os() == "windows";
    let same = |a: &str, b: &str| if windows { a.eq_ignore_ascii_case(b) } else { a == b };
    let mut found = Vec::new();
    if args.has("list") {
        found = all;
    } else if args.value("id").is_some() {
        for id in texts("id") {
            match all.iter().find(|z| same(&id_of(z), &id)) {
                Some(zone) => found.push(zone.clone()),
                None => return failed("timezone", format!("The time zone ID '{id}' was not found on the local computer.")),
            }
        }
    } else if args.value("name").is_some() {
        for name in texts("name") {
            let matched: Vec<Value> = all.iter().filter(|z| crate::glob::matches(&name, &z.field("StandardName").map(|v| v.to_text()).unwrap_or_default(), true)).cloned().collect();
            if matched.is_empty() {
                return failed("timezone", format!("The time zone name '{name}' was not found on the local computer."));
            }
            found.extend(matched);
        }
    } else {
        // (The TZ variable names the zone where it's set, as .NET reads it; else the operating system's)
        let id = shell.env_var("TZ").map(|t| t.trim_start_matches(':').to_string()).filter(|t| !t.is_empty()).or_else(|| shell.system.time_zone()).unwrap_or_else(|| "UTC".into());
        match all.iter().find(|z| same(&id_of(z), &id)) {
            Some(zone) => found.push(zone.clone()),
            None => return failed("timezone", format!("The time zone ID '{id}' was not found on the local computer.")),
        }
    }
    for zone in found {
        shell.emit(out, zone);
    }
    Ok(())
}

/// `psdrive [--name patterns] [--provider name]`: PowerShell's drives, as Get-PSDrive lists them: the file system's
/// (with how much of each disk is used and free), and PowerShell's own (Alias, Env, Function, Variable ...).
pub fn psdrive(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("psdrive", call.args, &call.bare, &["name=", "provider="])?;
    let mut names: Vec<String> = args.value("name").map(|v| v.clone().into_items().iter().map(Value::to_text).collect()).unwrap_or_default();
    names.extend(args.take_rest().into_iter().flat_map(Value::into_items).map(|v| v.to_text()));
    let provider = args.text("provider");
    let windows = shell.system.os() == "windows";
    let temp = {
        let dir = shell.temp_folder();
        let sep = if windows { '\\' } else { '/' };
        if dir.ends_with(sep) { dir } else { format!("{dir}{sep}") }
    };
    let cwd = crate::value::path_text(&shell.cwd);
    // (Each drive: its name, provider, root and description; disks with their space)
    let mut drives: Vec<(String, &str, String, String)> = Vec::new();
    if windows {
        for root in shell.system.drives() {
            drives.push((root.trim_end_matches([':', '\\']).to_string(), "FileSystem", root, String::new()));
        }
    } else {
        drives.push(("/".into(), "FileSystem", "/".into(), "/".into()));
    }
    drives.push(("Alias".into(), "Alias", String::new(), "Drive containing a view of the aliases stored in session state.".into()));
    if windows {
        drives.push(("Cert".into(), "Certificate", "\\".into(), "X509 Certificate Provider".into()));
    }
    drives.push(("Env".into(), "Environment", String::new(), "Drive containing a view of the environment variables for the process.".into()));
    drives.push(("Function".into(), "Function", String::new(), "Drive containing a view of the functions stored in session state.".into()));
    if windows {
        drives.push(("HKCU".into(), "Registry", "HKEY_CURRENT_USER".into(), "The software settings for the current user".into()));
        drives.push(("HKLM".into(), "Registry", "HKEY_LOCAL_MACHINE".into(), "The configuration settings for the local computer".into()));
    }
    drives.push(("Temp".into(), "FileSystem", temp, "Drive that maps to the temporary directory path for the current user".into()));
    drives.push(("Variable".into(), "Variable", String::new(), "Drive containing a view of the variables stored in session state.".into()));
    if windows {
        drives.push(("WSMan".into(), "WSMan", String::new(), "Root of WsMan Provider".into()));
    }
    let mut shown = 0;
    for (name, kind, root, description) in drives {
        if !names.is_empty() && !names.iter().any(|n| crate::glob::matches(n, &name, true)) {
            continue;
        }
        if provider.as_ref().is_some_and(|p| !p.eq_ignore_ascii_case(kind) && !p.eq_ignore_ascii_case(&format!("Microsoft.PowerShell.Core\\{kind}"))) {
            continue;
        }
        shown += 1;
        let space = if kind == "FileSystem" { shell.system.disk_space(std::path::Path::new(&root)).ok() } else { None };
        let gb = |bytes: u64| Value::Float((bytes as f64 / f64::from(1u32 << 30) * 100.0).round() / 100.0);
        // (The folder here, from the drive's root, when it's on this drive)
        let location = if kind == "FileSystem" && cwd.starts_with(&root) { cwd[root.len()..].trim_start_matches(['/', '\\']).to_string() } else { String::new() };
        let mut map = Map::new();
        map.insert("Name", Value::Str(name));
        map.insert("Used (GB)", space.map(|(used, _)| gb(used)).unwrap_or(Value::Null));
        map.insert("Free (GB)", space.map(|(_, free)| gb(free)).unwrap_or(Value::Null));
        map.insert("Provider", Value::from(kind));
        map.insert("Root", Value::Str(root));
        map.insert("CurrentLocation", Value::Str(location));
        map.insert("Used", space.map(|(used, _)| Value::Int(used as i64)).unwrap_or(Value::Null));
        map.insert("Free", space.map(|(_, free)| Value::Int(free as i64)).unwrap_or(Value::Null));
        map.insert("Description", Value::Str(description));
        map.insert("PSView", Value::list([14, -10, -13, 13, 26, 0].iter().map(|w| Value::Int(*w)).collect()));
        shell.emit(out, Value::map(map));
    }
    if shown == 0
        && let Some(name) = names.iter().find(|n| !crate::glob::is_pattern(n))
    {
        return failed("psdrive", format!("Cannot find drive. A drive with the name '{name}' does not exist."));
    }
    Ok(())
}

/// `to-clixml [--path file] [--no-clobber] [--input value] [values]`: the values (or the input, or one value given
/// whole, list or not) as one CLIXML document, as ConvertTo-CliXml writes them, or written to a file as
/// Export-Clixml does.
pub fn to_clixml(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("to-clixml", call.args, &call.bare, &["path=", "no-clobber", "input="])?;
    let values = match args.value("input") {
        Some(one) => vec![one.clone()],
        None => subjects(call.input, args.take_rest()),
    };
    let text = super::clixml::write(&values);
    match args.value("path") {
        Some(file) => {
            let path = path_of(shell, file)?;
            if args.has("no-clobber") && path.exists() {
                return failed("to-clixml", format!("The file '{}' already exists.", crate::value::path_text(&path)));
            }
            super::fs::write_whole(&path, text.as_bytes()).or_else(|e| failed("to-clixml", format!("{}: {e}", file.to_text())))
        }
        None => {
            shell.emit(out, Value::Str(text));
            Ok(())
        }
    }
}

/// `from-clixml [--path] [texts]`: the values CLIXML holds (a file's, with --path), as Import-Clixml and
/// ConvertFrom-CliXml read them.
pub fn from_clixml(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("from-clixml", call.args, &call.bare, &["path"])?;
    for value in subjects(call.input, args.take_rest()) {
        let text = if args.has("path") {
            let path = path_of(shell, &value)?;
            let bytes = std::fs::read(&path).or_else(|_| failed("from-clixml", format!("Cannot find path '{}' because it does not exist.", crate::value::path_text(&path))))?;
            read_text_file(&bytes)
        } else {
            value.to_text()
        };
        let system = shell.system.clone();
        let values = super::clixml::read(&text, &|secs| system.local_offset(secs)).map_err(|e| Flow::Fail(format!("from-clixml: the CLIXML can't be read: {e}")))?;
        for item in values {
            shell.emit(out, item);
        }
    }
    Ok(())
}

/// `update-list [--add list] [--remove list] [--replace list] list`: a list changed as Update-List changes one:
/// items added at its end, each removed once (its first copy), or all of it replaced.
pub fn update_list(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("update-list", call.args, &call.bare, &["add=", "remove=", "replace="])?;
    let mut list: Vec<Value> = args.take_rest().into_iter().flat_map(Value::into_items).collect();
    let items = |key: &str| args.value(key).map(|v| v.clone().into_items());
    if let Some(replace) = items("replace") {
        list = replace;
    }
    for gone in items("remove").unwrap_or_default() {
        if let Some(at) = list.iter().position(|v| equals(v, &gone)) {
            list.remove(at);
        }
    }
    list.extend(items("add").unwrap_or_default());
    shell.emit(out, Value::list(list));
    Ok(())
}

/// A value's .NET type, as ConvertTo-Xml names it.
fn dotnet_type(value: &Value) -> String {
    let name = match value {
        Value::Null => "System.Object",
        Value::Bool(_) => "System.Boolean",
        Value::Int(n) if i32::try_from(*n).is_ok() => "System.Int32",
        Value::Int(_) => "System.Int64",
        Value::Float(_) => "System.Double",
        Value::Str(_) | Value::File(_) => "System.String",
        Value::List(items) => return items.borrow().type_name().to_string(),
        Value::Map(map) => map.borrow().1.type_name(),
        Value::Block(_) => "System.Management.Automation.ScriptBlock",
        Value::Date(_) => "System.DateTime",
        Value::Span(_) => "System.TimeSpan",
        Value::Version(_) => "System.Version",
    };
    name.to_string()
}

/// An object as PowerShell writes it as text inside another (`@{B=1}`).
fn object_text(value: &Value) -> String {
    // (A list or object holding itself is written once: where it's met again, as its type's name)
    let Some(_walking) = crate::value::walk_into("object-text", value) else { return dotnet_type(value) };
    match value {
        Value::Map(map) if map.borrow().1 == MapKind::Object && !map.borrow().0.iter().any(|(k, _)| k == "ToString") => {
            let fields: Vec<String> = map.borrow().0.iter().filter(|(k, _)| !crate::ps_format::VIEW_KEYS.contains(&k.as_str())).map(|(k, v)| format!("{k}={}", object_text(v))).collect();
            format!("@{{{}}}", fields.join("; "))
        }
        Value::Map(map) if map.borrow().1.is_table() => map.borrow().1.type_name().into(),
        Value::List(items) => items.borrow().iter().map(object_text).collect::<Vec<_>>().join(" "),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        other => other.to_text(),
    }
}

/// One `<Property>` (or `<Object>`) of ConvertTo-Xml, with what it holds, `depth` levels in.
fn xml_property(lines: &mut Vec<(usize, String)>, tag: &str, name: Option<&str>, value: &Value, level: usize, depth: usize, typed: bool) {
    let mut attributes = String::new();
    if let Some(name) = name {
        attributes.push_str(&format!(" Name=\"{}\"", super::clixml::xml_escape(name).replace('"', "&quot;")));
    }
    if typed {
        attributes.push_str(&format!(" Type=\"{}\"", dotnet_type(value)));
    }
    let child = |lines: &mut Vec<(usize, String)>, name: Option<&str>, value: &Value| xml_property(lines, "Property", name, value, level + 1, depth, typed);
    // (A list or map holding itself is written once: where it's met again, as its text)
    let Some(_walking) = crate::value::walk_into("xml", value) else {
        lines.push((level, format!("<{tag}{attributes}>{}</{tag}>", super::clixml::xml_escape(&dotnet_type(value)))));
        return;
    };
    match value {
        Value::Null => lines.push((level, format!("<{tag}{attributes} />"))),
        Value::List(items) => {
            lines.push((level, format!("<{tag}{attributes}>")));
            for item in items.borrow().iter() {
                child(lines, None, item);
            }
            lines.push((level, format!("</{tag}>")));
        }
        Value::Map(map) if map.borrow().1.is_table() => {
            lines.push((level, format!("<{tag}{attributes}>")));
            for (key, item) in &map.borrow().0 {
                child(lines, Some("Key"), &Value::Str(key.clone()));
                child(lines, Some("Value"), item);
            }
            lines.push((level, format!("</{tag}>")));
        }
        Value::Map(map) if map.borrow().get("ToString").is_none() => {
            lines.push((level, format!("<{tag}{attributes}>")));
            let map = map.borrow();
            let fields = map.0.iter().filter(|(k, _)| !crate::ps_format::VIEW_KEYS.contains(&k.as_str()));
            if level > depth {
                // (Deeper than -Depth: the object as text, then its members as text)
                lines.push((level + 1, format!("<Property{}>{}</Property>", if typed { " Type=\"System.String\"" } else { "" }, super::clixml::xml_escape(&object_text(value)))));
                for (key, item) in fields {
                    let kind = if typed { " Type=\"System.Management.Automation.PSNoteProperty\"" } else { "" };
                    lines.push((level + 1, format!("<Property Name=\"{key}\"{kind}>{}</Property>", super::clixml::xml_escape(&object_text(item)))));
                }
            } else {
                for (key, item) in fields {
                    child(lines, Some(key), item);
                }
            }
            lines.push((level, format!("</{tag}>")));
        }
        other => lines.push((level, format!("<{tag}{attributes}>{}</{tag}>", super::clixml::xml_escape(&object_text(other))))),
    }
}

/// `to-xml [--stream] [--no-types] [--depth n] [values]`: the values (or the input) as XML, as ConvertTo-Xml -As
/// String writes them (each line a text of its own with --stream, as -As Stream).
pub fn to_xml(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("to-xml", call.args, &call.bare, &["stream", "no-types", "depth=", "input="])?;
    let values = match args.value("input") {
        Some(one) => vec![one.clone()],
        None => subjects(call.input, args.take_rest()),
    };
    let depth = args.number("to-xml", "depth")?.unwrap_or(1).max(0) as usize;
    let mut lines: Vec<(usize, String)> = vec![(0, "<?xml version=\"1.0\" encoding=\"utf-8\"?>".into()), (0, "<Objects>".into())];
    for value in &values {
        xml_property(&mut lines, "Object", None, value, 1, depth, !args.has("no-types"));
    }
    lines.push((0, "</Objects>".into()));
    if args.has("stream") {
        for (_, line) in lines {
            shell.emit(out, Value::Str(line));
        }
    } else {
        let text: Vec<String> = lines.into_iter().map(|(level, line)| format!("{}{line}", "  ".repeat(level))).collect();
        shell.emit(out, Value::Str(text.join("\n")));
    }
    Ok(())
}

/// `set-date [--adjust span] [date]`: sets the computer's clock to a date (or moves it by a length of time), as
/// Set-Date does, putting out the date set.
pub fn set_date(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("set-date", call.args, &call.bare, &["adjust="])?;
    let ms = match (args.value("adjust"), args.rest.first().or(call.input.as_ref().and_then(|i| i.first()))) {
        (Some(adjust), _) => {
            let secs = match adjust {
                Value::Span(secs) => *secs,
                // (A number is ticks, as [timespan] reads one)
                Value::Int(ticks) => *ticks as f64 / 10_000_000.0,
                Value::Str(text) if text.parse::<i64>().is_ok() => text.parse::<i64>().unwrap_or(0) as f64 / 10_000_000.0,
                other => crate::clock::parse_span(&other.to_text()).ok_or_else(|| Flow::Fail(format!("set-date: '{}' isn't a length of time", other.to_text())))?,
            };
            shell.system.now_ms() + (secs * 1000.0) as i64
        }
        (None, Some(Value::Date(date))) => date.ms,
        (None, Some(other)) => {
            let system = shell.system.clone();
            crate::clock::parse(&other.to_text(), |secs| system.local_offset(secs)).map(|d| d.ms).ok_or_else(|| Flow::Fail(format!("set-date: '{}' isn't a date", other.to_text())))?
        }
        (None, None) => return failed("set-date", "needs a date or --adjust"),
    };
    // (Said as .NET says it: "Operation not permitted", without the error's number)
    shell.system.set_time(ms).or_else(|e| {
        let text = e.to_string();
        failed("set-date", text.split(" (os error").next().unwrap_or(&text).to_string())
    })?;
    shell.emit(out, Value::Date(shell.date_at(ms)));
    Ok(())
}

/// `mail --from address --to addresses [--subject s] [--body text] [--html] [--cc addresses] [--bcc addresses]
/// [--attach files] [--priority p] [--server host] [--port n] [--ssl] [--credential map]`: sends an email through an
/// SMTP server (by curl), as Send-MailMessage does.
pub fn mail(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let args = Args::parse(
        "mail",
        call.args,
        &call.bare,
        &["from=", "to=", "subject=", "body=", "html", "cc=", "bcc=", "attach=", "priority=", "server=", "port=", "ssl", "credential=", "encoding="],
    )?;
    let list = |key: &str| -> Vec<String> { args.value(key).map(|v| v.clone().into_items().iter().map(Value::to_text).filter(|t| !t.is_empty()).collect()).unwrap_or_default() };
    let Some(server) = args.text("server").filter(|s| !s.is_empty()) else {
        return failed("mail", "The email cannot be sent because no SMTP server was specified. You must specify an SMTP server by using either the SmtpServer parameter or the $PSEmailServer variable.");
    };
    let from = args.text("from").unwrap_or_default();
    let (to, cc, bcc) = (list("to"), list("cc"), list("bcc"));
    // (A line end in a header's value would start a header of the script's data's choosing, as .NET's MailMessage refuses)
    let subject = args.text("subject").unwrap_or_default();
    let attachments = list("attach");
    let headers = [&from, &subject].into_iter().chain(&to).chain(&cc).chain(&bcc).chain(&attachments);
    if let Some(bad) = headers.into_iter().find(|v| v.contains(['\r', '\n'])) {
        return failed("mail", format!("'{}' can't hold a line end", bad.escape_debug()));
    }
    let body = match call.input {
        Some(items) if args.value("body").is_none() => values_text(&items),
        _ => args.text("body").unwrap_or_default(),
    };
    let now = shell.now();
    let offset = now.offset;
    let stamp = format!("{} {}{:02}{:02}", now.format("ddd, dd MMM yyyy HH:mm:ss"), if offset < 0 { '-' } else { '+' }, offset.abs() / 60, offset.abs() % 60);
    let mut message = String::from("MIME-Version: 1.0\r\n");
    message.push_str(&format!("From: {from}\r\n"));
    message.push_str(&format!("To: {}\r\n", to.join(", ")));
    if !cc.is_empty() {
        message.push_str(&format!("Cc: {}\r\n", cc.join(", ")));
    }
    match args.text("priority").map(|p| p.to_lowercase()).as_deref() {
        Some("high") => message.push_str("X-Priority: 1\r\nPriority: urgent\r\nImportance: high\r\n"),
        Some("low") => message.push_str("X-Priority: 5\r\nPriority: non-urgent\r\nImportance: low\r\n"),
        _ => {}
    }
    message.push_str(&format!("Date: {stamp}\r\n"));
    message.push_str(&format!("Subject: {subject}\r\n"));
    let kind = if args.has("html") { "text/html" } else { "text/plain" };
    let encoded = |bytes: &[u8]| -> String {
        let text = crate::hash::base64(bytes);
        text.as_bytes().chunks(76).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("\r\n")
    };
    if attachments.is_empty() {
        message.push_str(&format!("Content-Type: {kind}; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", encoded(body.as_bytes())));
    } else {
        let boundary = format!("--boundary_{:016x}", super::data::next_random());
        message.push_str(&format!("Content-Type: multipart/mixed; boundary={boundary}\r\n\r\n"));
        message.push_str(&format!("--{boundary}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", encoded(body.as_bytes())));
        for file in &attachments {
            let path = shell.path(file);
            let bytes = std::fs::read(&path).or_else(|_| failed("mail", format!("Could not find file '{}'.", crate::value::path_text(&path))))?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            message.push_str(&format!(
                "--{boundary}\r\nContent-Type: application/octet-stream; name={name}\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment\r\n\r\n{}\r\n",
                encoded(&bytes)
            ));
        }
        message.push_str(&format!("--{boundary}--\r\n"));
    }
    let port = args.number("mail", "port")?.unwrap_or(25);
    // (The address and the sign-in go in curl's config file, not on its command line, where every user of the
    // computer can read them)
    let mut options = vec![("url", format!("smtp://{server}:{port}"))];
    let mut words = vec!["--silent".to_string(), "--show-error".into(), "--mail-from".into(), format!("<{from}>")];
    for rcpt in to.iter().chain(&cc).chain(&bcc) {
        words.push("--mail-rcpt".into());
        words.push(format!("<{rcpt}>"));
    }
    if args.has("ssl") {
        words.push("--ssl-reqd".into());
    }
    if let Some(credential) = args.value("credential") {
        let user = credential.field("UserName").map(|u| u.to_text()).unwrap_or_default();
        let password = credential.field("Password").map(|p| secret_of(&p)).unwrap_or_default();
        options.push(("user", format!("{user}:{password}")));
    }
    words.push("--upload-file".into());
    words.push("-".into());
    let curl = super::machine::program(shell, "curl", "mail")?;
    let config = super::machine::CurlConfig::new("mail", &options)?;
    words.extend(config.words());
    let (code, _, err) = super::machine::captured(shell, curl, words, Some(message.into_bytes()))?;
    drop(config);
    if code != 0 {
        return failed("mail", err.trim().trim_start_matches("curl: ").to_string());
    }
    Ok(())
}

/// An XML element as PowerShell shows one: its attributes and child elements as properties (a child of text alone
/// as its text), its `#text`, and Name, LocalName, InnerText, InnerXml and OuterXml.
fn xml_node(element: &super::clixml::Element) -> Value {
    let mut map = Map::new();
    for (name, value) in &element.attributes {
        map.insert(name.clone(), Value::Str(value.clone()));
    }
    for child in &element.children {
        let value = if child.attributes.is_empty() && child.children.is_empty() { Value::Str(child.text.clone()) } else { xml_node(child) };
        match map.0.iter_mut().find(|(k, _)| *k == child.name) {
            Some((_, Value::List(items))) => items.borrow_mut().push(value),
            Some((_, had)) => *had = Value::list(vec![had.clone(), value]),
            None => map.insert(child.name.clone(), value),
        }
    }
    if !element.texts.is_empty() {
        map.insert("#text", Value::Str(element.texts.iter().map(|(_, t)| t.as_str()).collect()));
    }
    map.insert("Name", Value::Str(element.name.clone()));
    map.insert("LocalName", Value::Str(element.name.rsplit(':').next().unwrap_or(&element.name).to_string()));
    map.insert("InnerText", Value::Str(super::xpath::inner_text(element)));
    map.insert("InnerXml", Value::Str(super::xpath::inner_xml(element)));
    map.insert("OuterXml", Value::Str(super::xpath::outer_xml(element)));
    map.insert("ToString", Value::Str(element.name.clone()));
    Value::map(map)
}

/// `select-xml --xpath path [--path] [texts or files]`: what an XPath finds in XML (or XML files, with --path), as
/// Select-Xml gives it: each node found, with its Path (InputStream, or the file) and the Pattern.
pub fn select_xml(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("select-xml", call.args, &call.bare, &["xpath=", "path"])?;
    let Some(xpath) = args.text("xpath") else { return failed("select-xml", "needs --xpath") };
    for value in subjects(call.input, args.take_rest()) {
        let (text, from) = if args.has("path") {
            let path = path_of(shell, &value)?;
            let bytes = std::fs::read(&path).or_else(|_| failed("select-xml", format!("Cannot find path '{}' because it does not exist.", crate::value::path_text(&path))))?;
            (read_text_file(&bytes), crate::value::path_text(&path))
        } else {
            (value.to_text(), "InputStream".to_string())
        };
        let root = super::clixml::parse_xml(&text).map_err(|e| Flow::Fail(format!("select-xml: the XML can't be read: {e}")))?;
        let document = super::clixml::Element { name: "#document".into(), children: vec![root], ..Default::default() };
        let found = super::xpath::select(&document, &xpath).map_err(|e| Flow::Fail(format!("select-xml: {e}")))?;
        for hit in found {
            let node = match &hit {
                super::xpath::Hit::Element(element) => xml_node(element),
                super::xpath::Hit::Attribute(element, at) => {
                    let (name, value) = &element.attributes[*at];
                    let mut map = Map::new();
                    map.insert("#text", Value::Str(value.clone()));
                    map.insert("Name", Value::Str(name.clone()));
                    map.insert("Value", Value::Str(value.clone()));
                    map.insert("InnerText", Value::Str(value.clone()));
                    map.insert("OuterXml", Value::Str(format!("{name}=\"{}\"", super::clixml::xml_escape(value).replace('"', "&quot;"))));
                    map.insert("ToString", Value::Str(name.clone()));
                    Value::map(map)
                }
                super::xpath::Hit::Text(text) => {
                    let mut map = Map::new();
                    map.insert("#text", Value::Str(text.clone()));
                    map.insert("Name", Value::from("#text"));
                    map.insert("Value", Value::Str(text.clone()));
                    map.insert("InnerText", Value::Str(text.clone()));
                    map.insert("ToString", Value::from("#text"));
                    Value::map(map)
                }
            };
            let mut result = Map::new();
            result.insert("Node", node);
            result.insert("Path", Value::Str(from.clone()));
            result.insert("Pattern", Value::Str(xpath.clone()));
            shell.emit(out, Value::map(result));
        }
    }
    Ok(())
}

/// Random bytes from the operating system, fit for secrets, as Get-SecureRandom's are.
pub fn secure_bytes(buffer: &mut [u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom")?.read_exact(buffer)
    }
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        unsafe extern "system" {
            #[link_name = "SystemFunction036"]
            fn RtlGenRandom(buffer: *mut u8, length: u32) -> u8;
        }
        // SAFETY: the buffer is as long as the length says.
        if unsafe { RtlGenRandom(buffer.as_mut_ptr(), buffer.len() as u32) } == 0 {
            return Err(std::io::Error::other("the computer gave no random bytes"));
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = buffer;
        Err(std::io::Error::other("this computer gives no random bytes for secrets"))
    }
}

#[cfg(test)]
#[path = "portable_tests.rs"]
mod tests;
