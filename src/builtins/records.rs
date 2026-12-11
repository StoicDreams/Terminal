//! Records: grouping, a value's members, CSV both ways, and maps with keys made as the script runs.

use super::{Args, Call, failed, path_of, subjects};
use crate::shell::{Flow, Out, Res, Shell};
use crate::value::{Map, Value};

/// `group [--by fields] [--no-element]`: the input grouped by a field (or a block run with each as `$it`), as
/// Group-Object: {Count, Name, Group}, in the order each group was first seen.
pub fn group(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("group", call.args, &call.bare, &["by|property=", "no-element", "i|case-sensitive"])?;
    let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
    let keys: Vec<Value> = args.value("by").cloned().map(Value::into_items).unwrap_or_default();
    for item in super::list::without_nulls(call.input.unwrap_or_default()) {
        let mut parts = Vec::new();
        for key in &keys {
            parts.push(match key {
                Value::Block(block) => crate::shell::collapse(shell.run_with_it(block, item.clone())?),
                other => item.field(&other.to_text()).unwrap_or(Value::Null),
            });
        }
        let name = if keys.is_empty() { item.to_text() } else { parts.iter().map(Value::to_text).collect::<Vec<_>>().join(", ") };
        // (Names differing only in case are one group, as Group-Object makes them, unless case-sensitive)
        let same = |a: &str| if args.has("case-sensitive") { a == name } else { a.to_lowercase() == name.to_lowercase() };
        match groups.iter_mut().find(|(n, _)| same(n)) {
            Some((_, members)) => members.push(item),
            None => groups.push((name, vec![item])),
        }
    }
    for (name, members) in groups {
        let mut map = Map::new();
        map.insert("Count", Value::Int(members.len() as i64));
        map.insert("Name", Value::Str(name));
        if !args.has("no-element") {
            map.insert("Group", Value::list(members));
        }
        shell.emit(out, Value::map(map));
    }
    Ok(())
}

/// `members [value]`: a value's fields as {Name, MemberType: NoteProperty, Definition}, as Get-Member shows an
/// object's properties.
pub fn members(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut seen: Vec<String> = Vec::new();
    for value in subjects(call.input, call.args) {
        let names: Vec<(String, Value)> = match &value {
            Value::Map(map) => map.borrow().0.clone(),
            Value::File(_) => ["Name", "FullName", "Extension", "Length", "LastWriteTime", "DirectoryName"].iter().map(|n| (n.to_string(), value.field(n).unwrap_or(Value::Null))).collect(),
            _ => Vec::new(),
        };
        for (name, field) in names {
            if seen.contains(&name) {
                continue;
            }
            seen.push(name.clone());
            let mut map = Map::new();
            map.insert("Name", Value::Str(name.clone()));
            map.insert("MemberType", Value::Str("NoteProperty".into()));
            map.insert("Definition", Value::Str(format!("{} {name}={}", field.type_name(), field.to_text())));
            shell.emit(out, Value::map(map));
        }
    }
    Ok(())
}

/// The fields of one CSV line, quotes ("" for a quote inside) read as .NET's CSV does.
fn csv_fields(line: &str, delimiter: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            c if c == delimiter && !quoted => fields.push(std::mem::take(&mut field)),
            c => field.push(c),
        }
    }
    fields.push(field);
    fields
}

/// CSV text's lines as records, a quoted field's line ends kept in it.
fn csv_records(text: &str) -> Vec<String> {
    let mut records = Vec::new();
    let mut record = String::new();
    for line in text.lines() {
        if !record.is_empty() {
            record.push('\n');
        }
        record.push_str(line);
        if record.chars().filter(|c| *c == '"').count() % 2 == 0 {
            records.push(std::mem::take(&mut record));
        }
    }
    if !record.is_empty() {
        records.push(record);
    }
    records
}

/// `from-csv [-d delimiter] [--header names] [--path file] [text]`: CSV as records (maps by the header's names), as
/// Import-Csv and ConvertFrom-Csv.
pub fn from_csv(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("from-csv", call.args, &call.bare, &["d|delimiter=", "header=", "path="])?;
    let delimiter = args.text("delimiter").and_then(|d| d.chars().next()).unwrap_or(',');
    let text = match args.value("path") {
        Some(path) => {
            let path = path_of(shell, path)?;
            std::fs::read_to_string(&path).map_err(|e| Flow::Fail(format!("from-csv: {}: {e}", path.display())))?
        }
        None => subjects(call.input, args.rest.clone()).iter().map(Value::to_text).collect::<Vec<_>>().join("\n"),
    };
    let mut records = csv_records(text.strip_prefix('\u{feff}').unwrap_or(&text)).into_iter().filter(|r| !r.trim().is_empty() && !r.starts_with("#TYPE"));
    let header: Vec<String> = match args.value("header") {
        Some(names) => names.clone().into_items().iter().map(Value::to_text).collect(),
        None => match records.next() {
            Some(line) => csv_fields(&line, delimiter),
            None => return Ok(()),
        },
    };
    for record in records {
        let fields = csv_fields(&record, delimiter);
        let mut map = Map::new();
        for (i, name) in header.iter().enumerate() {
            map.insert(name.clone(), fields.get(i).map(|f| Value::Str(f.clone())).unwrap_or(Value::Null));
        }
        shell.emit(out, Value::map(map));
    }
    Ok(())
}

fn csv_quote(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// `to-csv [-d delimiter] [--no-header] [--path file] [-a]`: records as CSV (each field quoted, the first record's
/// fields the header), as ConvertTo-Csv; with --path written to the file, as Export-Csv (-a adds to it).
pub fn to_csv(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("to-csv", call.args, &call.bare, &["d|delimiter=", "no-header|noheader", "path=", "a|append"])?;
    let delimiter = args.text("delimiter").unwrap_or_else(|| ",".into());
    let records = subjects(call.input, args.rest.clone());
    let path = args.value("path").map(|p| path_of(shell, p)).transpose()?;
    let appending = args.has("append") && path.as_ref().is_some_and(|p| p.exists());
    let Some(first) = records.first() else {
        if let Some(path) = path.filter(|_| !appending) {
            super::fs::write_whole(&path, b"").map_err(|e| Flow::Fail(format!("to-csv: {}: {e}", path.display())))?;
        }
        return Ok(());
    };
    let names: Vec<String> = match first {
        Value::Map(map) => map.borrow().keys().cloned().collect(),
        _ => vec!["Value".into()],
    };
    let mut lines = Vec::new();
    if !args.has("no-header") && !appending {
        lines.push(names.iter().map(|n| csv_quote(n)).collect::<Vec<_>>().join(&delimiter));
    }
    for record in &records {
        let fields: Vec<String> = names
            .iter()
            .map(|n| match record {
                Value::Map(_) => record.field(n).map(|v| csv_quote(&v.to_text())).unwrap_or_default(),
                other => csv_quote(&other.to_text()),
            })
            .collect();
        lines.push(fields.join(&delimiter));
    }
    match path {
        Some(path) => {
            let mut text = lines.join("\n");
            text.push('\n');
            let result = if appending { super::fs::append(&path, text.as_bytes()) } else { super::fs::write_whole(&path, text.as_bytes()) };
            result.map_err(|e| Flow::Fail(format!("to-csv: {}: {e}", path.display())))
        }
        None => {
            for line in lines {
                shell.emit(out, Value::Str(line));
            }
            Ok(())
        }
    }
}

/// `object [map]`: a map made an object (a record), as PowerShell's [pscustomobject] makes a hashtable one.
pub fn object(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in subjects(call.input, call.args) {
        match value {
            Value::Map(map) => {
                // (A new object, as [pscustomobject] makes one from the hashtable)
                let mut map = crate::value::owned(map);
                map.1 = crate::value::MapKind::Object;
                shell.emit(out, Value::map(map));
            }
            other => shell.emit(out, other),
        }
    }
    Ok(())
}

/// `ordered [map]`: a map made an ordered dictionary, as PowerShell's `[ordered]@{}` is: keys and values, as a
/// hashtable's, named System.Collections.Specialized.OrderedDictionary.
pub fn ordered(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in subjects(call.input, call.args) {
        match value {
            Value::Map(map) => {
                let mut map = crate::value::owned(map);
                map.1 = crate::value::MapKind::Ordered;
                shell.emit(out, Value::map(map));
            }
            other => shell.emit(out, other),
        }
    }
    Ok(())
}

/// `map-of key value [key value ...]`: a map of keys made as the script runs, as `@{ (expr) = value }`.
pub fn map_of(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    if !call.args.len().is_multiple_of(2) {
        return failed("map-of", "needs a value for each key");
    }
    let mut map = Map::table();
    for pair in call.args.chunks(2) {
        map.insert(pair[0].to_text(), pair[1].clone());
    }
    shell.emit(out, Value::map(map));
    Ok(())
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;
