//! Windows' own stores: the registry (through reg, which every Windows has), its event logs (through wevtutil), and
//! its shortcuts (through Windows PowerShell's WScript.Shell, which every Windows has).

use super::{Args, Call, failed};
use crate::shell::{Flow, Out, Res, Shell};
use crate::system::{Captured, Input, Output, SharedWriter};
use crate::value::{Map, Value};

/// Runs a Windows program, giving its exit code, output and errors.
pub(super) fn windows_program(shell: &Shell, command: &str, name: &str, args: Vec<String>) -> Res<(i32, String, String)> {
    if shell.system.os() != "windows" {
        return failed(command, "works only on Windows");
    }
    let path = shell.env_var("PATH").unwrap_or_default().to_string();
    let Some(program) = shell.system.find(name, &path, &shell.cwd) else { return failed(command, format!("needs Windows' {name}")) };
    let spawn = shell.spawn(program, args);
    let (out, err) = (Captured::default(), Captured::default());
    let code = shell
        .system
        .run(&spawn, Input::Null, Output::Shared(SharedWriter::new(out.clone())), Output::Shared(SharedWriter::new(err.clone())))
        .map_err(|e| Flow::Fail(format!("{command}: {e}")))?;
    Ok((code, out.text(), err.text()))
}

/// Text as an XPath literal for an event query: in the quotes it doesn't hold, or joined with concat() when it holds
/// both, so a quote in it can't end the text and change the query.
fn xpath_literal(text: &str) -> String {
    if !text.contains('\'') {
        format!("'{text}'")
    } else if !text.contains('"') {
        format!("\"{text}\"")
    } else {
        let parts: Vec<String> = text.split('\'').map(|p| format!("'{p}'")).collect();
        format!("concat({})", parts.join(", \"'\", "))
    }
}

/// A PowerShell registry path (`HKCU:\Software\...`, `Registry::HKEY_...`) as reg names it (`HKCU\Software\...`).
pub fn reg_path(path: &str) -> String {
    let path = path.trim_start_matches("Microsoft.PowerShell.Core\\Registry::").trim_start_matches("Registry::");
    let path = path.replace('/', "\\");
    match path.split_once(':') {
        Some((hive, rest)) => format!("{}{}", hive.to_uppercase(), rest),
        None => path,
    }
}

/// reg query's lines for values: `    Name    REG_SZ    data`.
pub(super) fn reg_values(text: &str) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    for line in text.lines() {
        if !line.starts_with("    ") {
            continue;
        }
        let Some(at) = line.find("    REG_") else { continue };
        let name = line[..at].trim().to_string();
        let rest = &line[at + 4..];
        let (kind, data) = rest.split_once("    ").map(|(k, d)| (k.trim().to_string(), d.to_string())).unwrap_or((rest.trim().to_string(), String::new()));
        found.push((if name == "(Default)" { String::new() } else { name }, kind, data));
    }
    found
}

fn reg_value(kind: &str, data: &str) -> Value {
    match kind {
        // (Read as unsigned, as reg writes them: a QWORD of all ones is -1, as .NET's Int64 reads it)
        "REG_DWORD" => u32::from_str_radix(data.trim_start_matches("0x"), 16).map(|n| Value::Int(i64::from(n))).unwrap_or(Value::Str(data.into())),
        "REG_QWORD" => u64::from_str_radix(data.trim_start_matches("0x"), 16).map(|n| Value::Int(n as i64)).unwrap_or(Value::Str(data.into())),
        "REG_MULTI_SZ" => Value::list(data.split("\\0").filter(|s| !s.is_empty()).map(|s| Value::Str(s.into())).collect()),
        _ => Value::Str(data.into()),
    }
}

/// `registry get [--all] path [name]`, `registry set [--type t] path name value`, `registry remove path name`:
/// Windows' registry, as Get-ItemPropertyValue, Get-ItemProperty, Set-ItemProperty and Remove-ItemProperty.
pub fn registry(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("registry", call.args, &call.bare, &["all", "t|type="])?;
    let rest: Vec<String> = args.rest.iter().map(Value::to_text).collect();
    let (Some(action), Some(path)) = (rest.first(), rest.get(1)) else { return failed("registry", "needs get, set or remove, and a path") };
    let key = reg_path(path);
    let name = rest.get(2).cloned();
    match action.as_str() {
        "get" => {
            let mut words = vec!["query".to_string(), key];
            if let Some(name) = &name {
                words.extend(["/v".to_string(), name.clone()]);
            }
            let (code, text, err) = windows_program(shell, "registry", "reg", words)?;
            if code != 0 {
                return failed("registry", err.trim());
            }
            let values = reg_values(&text);
            if args.has("all") || name.is_none() {
                let mut map = Map::new();
                for (n, kind, data) in values {
                    map.insert(n, reg_value(&kind, &data));
                }
                shell.emit(out, Value::map(map));
            } else if let Some((_, kind, data)) = values.into_iter().next() {
                shell.emit(out, reg_value(&kind, &data));
            }
            Ok(())
        }
        "set" => {
            let (Some(name), Some(value)) = (name, args.rest.get(3)) else { return failed("registry", "set needs a name and a value") };
            let kind = match args.text("type").map(|t| t.to_lowercase()).as_deref() {
                Some("dword") => "REG_DWORD",
                Some("qword") => "REG_QWORD",
                Some("expandstring") => "REG_EXPAND_SZ",
                Some("multistring") => "REG_MULTI_SZ",
                Some("binary") => "REG_BINARY",
                _ if matches!(value, Value::Int(_)) => "REG_DWORD",
                _ => "REG_SZ",
            };
            let data = match value {
                Value::List(items) => items.borrow().iter().map(Value::to_text).collect::<Vec<_>>().join("\\0"),
                other => other.to_text(),
            };
            let words = vec!["add".into(), key, "/v".into(), name, "/t".into(), kind.into(), "/d".into(), data, "/f".into()];
            let (code, _, err) = windows_program(shell, "registry", "reg", words)?;
            if code != 0 { failed("registry", err.trim()) } else { Ok(()) }
        }
        "remove" => {
            let Some(name) = name else { return failed("registry", "remove needs a name") };
            let words = vec!["delete".into(), key, "/v".into(), name, "/f".into()];
            let (code, _, err) = windows_program(shell, "registry", "reg", words)?;
            if code != 0 { failed("registry", err.trim()) } else { Ok(()) }
        }
        other => failed("registry", format!("no '{other}': get, set or remove")),
    }
}

/// The text between `<tag ...>` and `</tag>` in XML, its entities read back.
fn xml_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = xml.find(&open)?;
    let after = xml[start..].find('>')? + start;
    if xml[..after].ends_with('/') {
        return Some(String::new());
    }
    let close = format!("</{tag}>");
    let end = xml[after..].find(&close)? + after;
    let text = &xml[after + 1..end];
    Some(text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
}

/// An attribute's value in the first `<tag ...>` of XML.
fn xml_attribute(xml: &str, tag: &str, name: &str) -> Option<String> {
    let start = xml.find(&format!("<{tag}"))?;
    let end = xml[start..].find('>')? + start;
    let element = &xml[start..end];
    // (Named whole, so Name isn't found inside EventSourceName)
    let at = element.find(&format!(" {name}="))? + name.len() + 2;
    // (Its value in quotes, as wevtutil writes it; anything else isn't read)
    let quote = element[at..].chars().next().filter(|q| matches!(q, '"' | '\''))?;
    let rest = &element[at + 1..];
    Some(rest[..rest.find(quote)?].to_string())
}

/// `win-events [--log names] [--filter map] [--max n]`: Windows' event log entries, newest first, as Get-WinEvent:
/// TimeCreated, Id, LevelDisplayName, ProviderName, LogName and Message. A filter map takes LogName, StartTime,
/// EndTime, Id, Level and ProviderName.
pub fn win_events(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("win-events", call.args, &call.bare, &["log=", "filter=", "max="])?;
    let filter = args.value("filter").cloned().unwrap_or(Value::Null);
    let field = |name: &str| filter.field(name).filter(|v| !matches!(v, Value::Null));
    let logs: Vec<String> = args.value("log").cloned().or_else(|| field("LogName")).map(|v| v.into_items().iter().map(Value::to_text).collect()).unwrap_or_default();
    if logs.is_empty() {
        return failed("win-events", "needs a log (System, Application ...)");
    }
    // (The filter's numbers as numbers, so its values can only be values in the query, never more of it)
    let numbers = |v: Value, key: &str| -> Res<Vec<i64>> {
        v.into_items().iter().map(|i| i.as_int().map_or_else(|| failed("win-events", format!("the filter's {key} needs numbers, not '{}'", i.to_text())), Ok)).collect()
    };
    let mut conditions = Vec::new();
    let time = |v: Value| match v {
        Value::Date(d) => crate::clock::Date::utc(d.ms).format("yyyy-MM-ddTHH:mm:ss.fffZ"),
        other => other.to_text(),
    };
    if let Some(start) = field("StartTime") {
        conditions.push(format!("TimeCreated[@SystemTime>={}]", xpath_literal(&time(start))));
    }
    if let Some(end) = field("EndTime") {
        conditions.push(format!("TimeCreated[@SystemTime<={}]", xpath_literal(&time(end))));
    }
    if let Some(id) = field("Id") {
        let ids = numbers(id, "Id")?.into_iter().map(|i| format!("EventID={i}")).collect::<Vec<_>>();
        conditions.push(format!("({})", ids.join(" or ")));
    }
    if let Some(level) = field("Level") {
        let levels = numbers(level, "Level")?.into_iter().map(|i| format!("Level={i}")).collect::<Vec<_>>();
        conditions.push(format!("({})", levels.join(" or ")));
    }
    if let Some(provider) = field("ProviderName") {
        conditions.push(format!("Provider[@Name={}]", xpath_literal(&provider.to_text())));
    }
    let query = if conditions.is_empty() { "*".to_string() } else { format!("*[System[{}]]", conditions.join(" and ")) };
    let max = args.number("win-events", "max")?;
    let mut found: Vec<(String, Map)> = Vec::new();
    for log in logs {
        let mut words = vec!["qe".to_string(), log.clone(), format!("/q:{query}"), "/f:RenderedXml".into(), "/rd:true".into()];
        if let Some(n) = max {
            words.push(format!("/c:{n}"));
        }
        let (code, text, err) = windows_program(shell, "win-events", "wevtutil", words)?;
        if code != 0 {
            return failed("win-events", err.trim());
        }
        for event in text.split("</Event>").filter(|e| e.contains("<Event")) {
            let when = xml_attribute(event, "TimeCreated", "SystemTime").unwrap_or_default();
            let mut map = Map::new();
            let system = shell.system.clone();
            let date = crate::clock::parse(&when, move |s| system.local_offset(s)).map(|d| Value::Date(shell.date_at(d.ms))).unwrap_or(Value::Str(when.clone()));
            map.insert("TimeCreated", date);
            map.insert("Id", xml_text(event, "EventID").and_then(|t| t.trim().parse().ok()).map(Value::Int).unwrap_or(Value::Null));
            // (The level's name is in RenderingInfo: System's Level before it is its number)
            let rendering = event.find("<RenderingInfo").map(|at| &event[at..]).unwrap_or_default();
            map.insert("LevelDisplayName", Value::Str(xml_text(rendering, "Level").filter(|l| !l.chars().all(|c| c.is_ascii_digit())).unwrap_or_default()));
            map.insert("ProviderName", Value::Str(xml_attribute(event, "Provider", "Name").unwrap_or_default()));
            map.insert("LogName", Value::Str(log.clone()));
            map.insert("Message", Value::Str(xml_text(event, "Message").unwrap_or_default()));
            found.push((when, map));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, map) in found.into_iter().take(max.map(|n| n.max(0) as usize).unwrap_or(usize::MAX)) {
        shell.emit(out, Value::map(map));
    }
    Ok(())
}

/// `shortcut link`: saves a Windows shortcut from a map of its ShortcutPath, TargetPath, Arguments,
/// WorkingDirectory, IconLocation and Description, as WScript.Shell's CreateShortcut(...).Save().
pub fn shortcut(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let Some(link) = call.args.first() else { return failed("shortcut", "needs the shortcut's map") };
    let get = |name: &str| crate::translate::ps_quoted(&link.field(name).map(|v| v.to_text()).unwrap_or_default());
    if get("ShortcutPath") == "''" {
        return failed("shortcut", "needs a ShortcutPath");
    }
    let script = format!(
        "$l = (New-Object -ComObject WScript.Shell).CreateShortcut({}); $l.TargetPath = {}; $l.Arguments = {}; $l.WorkingDirectory = {}; if ({}) {{ $l.IconLocation = {} }}; $l.Description = {}; $l.Save()",
        get("ShortcutPath"),
        get("TargetPath"),
        get("Arguments"),
        get("WorkingDirectory"),
        get("IconLocation"),
        get("IconLocation"),
        get("Description")
    );
    let (code, _, err) = windows_program(shell, "shortcut", "powershell", vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), script])?;
    if code != 0 { failed("shortcut", err.trim()) } else { Ok(()) }
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;
