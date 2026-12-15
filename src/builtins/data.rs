//! Matches, hashes, encodings, random values, dates, lengths of time and versions, and the commands that change a
//! list kept in a variable (as .NET's List, Queue, Stack and HashSet are changed).

use super::{Args, Call, failed, path_of, subjects};
use crate::shell::{Flow, Out, Res, Shell};
use crate::value::{Map, Value};
use std::cell::Cell;

/// A regex match as .NET's Match reads: Success, Value, Index, Length and its Groups (by number and name).
fn match_value(regex: &crate::regex::Regex, captures: Option<crate::regex::Captures>, text: &str) -> Value {
    let char_index = |byte: usize| text[..byte].chars().count() as i64;
    let mut map = Map::new();
    let Some(captures) = captures else {
        map.insert("Success", Value::Bool(false));
        map.insert("Value", Value::Str(String::new()));
        map.insert("Index", Value::Int(0));
        map.insert("Length", Value::Int(0));
        map.insert("Groups", Value::map(Map::groups()));
        return Value::map(map);
    };
    let whole = captures.get(0).expect("a match has its whole");
    map.insert("Success", Value::Bool(true));
    map.insert("Value", Value::Str(whole.as_str().to_string()));
    map.insert("Index", Value::Int(char_index(whole.start())));
    map.insert("Length", Value::Int(whole.as_str().chars().count() as i64));
    let names: Vec<Option<&str>> = regex.capture_names().collect();
    let mut groups = Map::groups();
    for (i, group) in captures.iter().enumerate() {
        let mut g = Map::new();
        g.insert("Success", Value::Bool(group.is_some()));
        g.insert("Value", Value::Str(group.map(|m| m.as_str().to_string()).unwrap_or_default()));
        g.insert("Index", Value::Int(group.map(|m| char_index(m.start())).unwrap_or(0)));
        g.insert("Length", Value::Int(group.map(|m| m.as_str().chars().count() as i64).unwrap_or(0)));
        let name = names.get(i).copied().flatten().map(str::to_string).unwrap_or_else(|| i.to_string());
        g.insert("Name", Value::Str(name.clone()));
        groups.insert(name, Value::map(g));
    }
    map.insert("Groups", Value::map(groups));
    Value::map(map)
}

fn pattern_of(args: &Args, pattern: &str) -> String {
    if args.has("ignore-case") { format!("(?i){pattern}") } else { pattern.to_string() }
}

/// `regex-match [-a] [-i] pattern [text]`: [regex]::Match (Success false when none) or, with -a, Matches.
pub fn regex_match(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("regex-match", call.args, &call.bare, &["a|all", "i|ignore-case"])?;
    let mut rest = args.take_rest();
    if rest.is_empty() {
        return failed("regex-match", "needs a pattern");
    }
    let pattern = rest.remove(0).to_text();
    let regex = super::regex_as(&pattern, &pattern_of(&args, &pattern)).map_err(|e| Flow::Fail(format!("regex-match: {e}")))?;
    for subject in subjects(call.input, rest) {
        let text = subject.to_text();
        if args.has("all") {
            let all: Vec<Value> = regex.captures_all(&text).map_err(|e| Flow::Fail(format!("regex-match: {e}")))?.into_iter().map(|c| match_value(&regex, Some(c), &text)).collect();
            shell.emit(out, Value::list(all));
        } else {
            let found = regex.captures(&text).map_err(|e| Flow::Fail(format!("regex-match: {e}")))?;
            shell.emit(out, match_value(&regex, found, &text));
        }
    }
    Ok(())
}

/// `match-lines [-a] [-c] [-s] [-v] [-q] [--show] pattern [--path files] [text]`: Select-String. Each matching line as
/// {Line, LineNumber, Path, Filename, Pattern, Matches}; ignoring case unless -c; -s the pattern as written; -a every
/// match in a line; -v lines that don't match; -q only whether any did; --show as `path:number:line` text.
pub fn match_lines(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse(
        "match-lines",
        call.args,
        &call.bare,
        &["a|all", "c|case-sensitive", "s|simple", "v|not", "q|quiet", "show", "path=", "first"],
    )?;
    let mut rest = args.take_rest();
    if rest.is_empty() {
        return failed("match-lines", "needs a pattern");
    }
    let patterns: Vec<String> = rest.remove(0).into_items().iter().map(Value::to_text).collect();
    let mut regexes = Vec::new();
    for pattern in &patterns {
        let mut text = if args.has("simple") { crate::regex::escape(pattern) } else { pattern.clone() };
        if !args.has("case-sensitive") {
            text = format!("(?i){text}");
        }
        match super::regex_as(pattern, &text) {
            Ok(regex) => regexes.push(regex),
            // (Select-String's pattern .NET can't read ends its statement, as the cmdlet's error does: said, and the
            // script goes on, unless a try or a stop at errors takes it)
            Err(e) if crate::value::powershell_text() => {
                let message = format!("The string {pattern} is not a valid regular expression: {e}");
                if shell.stops_at_errors() {
                    return Err(Flow::Error(message));
                }
                shell.write_err(&message);
                shell.status = 1;
                return Ok(());
            }
            Err(e) => return Err(Flow::Fail(format!("match-lines: {e}"))),
        }
    }
    // (Lines from files named by --path, or the input's or arguments' text, a value's each line)
    let mut sources: Vec<(String, Vec<String>)> = Vec::new();
    if let Some(paths) = args.value("path").cloned() {
        for path in paths.into_items() {
            let files: Vec<std::path::PathBuf> = match &path {
                Value::File(f) => vec![f.path.clone()],
                other => {
                    let text = other.to_text();
                    if text.contains(['*', '?']) {
                        // (The paths found are written from the shell's folder, so they're read from there too)
                        crate::glob::expand(&text, &shell.cwd).iter().map(|found| shell.path(found)).collect()
                    } else {
                        vec![path_of(shell, other)?]
                    }
                }
            };
            for file in files {
                let body = std::fs::read_to_string(&file).map_err(|e| Flow::Fail(format!("match-lines: {}: {e}", file.display())))?;
                sources.push((crate::value::path_text(&file), body.lines().map(str::to_string).collect()));
            }
        }
    } else {
        let lines: Vec<String> = subjects(call.input, rest)
            .iter()
            .flat_map(|v| match v {
                Value::File(f) => std::fs::read_to_string(&f.path).unwrap_or_default().lines().map(str::to_string).collect::<Vec<_>>(),
                other => vec![other.to_text()],
            })
            .collect();
        sources.push(("InputStream".into(), lines));
    }
    let mut any = false;
    'all: for (path, lines) in sources {
        for (i, line) in lines.iter().enumerate() {
            let found: Vec<(usize, crate::regex::Captures)> = regexes.iter().enumerate().filter_map(|(at, r)| r.captures(line).transpose().map(|c| c.map(|c| (at, c)))).collect::<Result<_, _>>().map_err(|e| Flow::Fail(format!("match-lines: {e}")))?;
            if found.is_empty() != args.has("not") {
                continue;
            }
            any = true;
            if args.has("quiet") {
                break 'all;
            }
            if args.has("show") {
                let text = if path == "InputStream" { line.clone() } else { format!("{path}:{}:{line}", i + 1) };
                shell.emit(out, Value::Str(text));
                continue;
            }
            let mut matches = Vec::new();
            let mut pattern = patterns.first().cloned().unwrap_or_default();
            if let Some((at, first)) = found.into_iter().next() {
                pattern = patterns[at].clone();
                let regex = &regexes[at];
                if args.has("all") {
                    matches.extend(regex.captures_all(line).map_err(|e| Flow::Fail(format!("match-lines: {e}")))?.into_iter().map(|c| match_value(regex, Some(c), line)));
                } else {
                    matches.push(match_value(regex, Some(first), line));
                }
            }
            let mut map = Map::new();
            map.insert("Line", Value::Str(line.clone()));
            map.insert("LineNumber", Value::Int(i as i64 + 1));
            map.insert("Path", Value::Str(path.clone()));
            map.insert("Filename", Value::Str(path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string()));
            map.insert("Pattern", Value::Str(pattern));
            map.insert("Matches", Value::list(matches));
            shell.emit(out, Value::map(map));
            if args.has("first") {
                break 'all;
            }
        }
    }
    if args.has("quiet") {
        shell.emit(out, Value::Bool(any));
    }
    Ok(())
}

thread_local! {
    static RANDOM: Cell<u64> = Cell::new({
        use std::hash::{BuildHasher, Hasher};
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        hasher.finish() | 1
    });
}

/// The next random number (SplitMix64, seeded by the process's random hash keys and the time).
pub fn next_random() -> u64 {
    RANDOM.with(|state| {
        let mut z = state.get().wrapping_add(0x9E37_79B9_7F4A_7C15);
        state.set(z);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    })
}

/// A random number from the operating system's randomness, for secrets.
fn secure_random() -> u64 {
    let mut bytes = [0u8; 8];
    // (Should the computer give none, the shell's own numbers, so a script carries on)
    if super::portable::secure_bytes(&mut bytes).is_err() {
        return next_random();
    }
    u64::from_le_bytes(bytes)
}

/// `guid [--format N|D|B|P]`: a new random GUID, as [guid]::NewGuid() (`--format N`: its 32 digits alone).
pub fn guid(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("guid", call.args, &call.bare, &["f|format=", "v7"])?;
    // (From the operating system's randomness, as NewGuid's: a GUID is often a secret or a name no one should guess,
    // and the shell's own numbers follow one another)
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&secure_random().to_le_bytes());
    bytes[8..].copy_from_slice(&secure_random().to_le_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    // (--v7: ordered by time, the milliseconds since 1970 first, as New-Guid makes them)
    if args.has("v7") {
        let ms = shell.system.now_ms().max(0) as u64;
        bytes[..6].copy_from_slice(&ms.to_be_bytes()[2..]);
        bytes[6] = (bytes[6] & 0x0f) | 0x70;
    }
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = crate::hash::hex(&bytes, false);
    let dashed = format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]);
    let text = match args.text("format").as_deref().map(str::to_uppercase).as_deref() {
        None | Some("D") => dashed,
        Some("N") => hex,
        Some("B") => format!("{{{dashed}}}"),
        Some("P") => format!("({dashed})"),
        Some(other) => return failed("guid", format!("no format '{other}' (N, D, B or P)")),
    };
    shell.emit(out, Value::Str(text));
    Ok(())
}

/// `random [--min n] [--max n] [--count n]`: Get-Random. A whole number from min (0) up to but not max, or with
/// input, `count` (1) of its items picked at random, none twice.
pub fn random(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("random", call.args, &call.bare, &["min|minimum=", "max|maximum=", "c|count=", "secure"])?;
    // (--secure: from the operating system's randomness, as Get-SecureRandom's numbers are)
    let next: fn() -> u64 = if args.has("secure") { secure_random } else { next_random };
    if let Some(mut items) = call.input.or_else(|| (!args.rest.is_empty()).then(|| args.rest.iter().cloned().flat_map(Value::into_items).collect())) {
        let count = args.number("random", "count")?.unwrap_or(1).max(0) as usize;
        let mut picked = Vec::new();
        while picked.len() < count && !items.is_empty() {
            let at = (next() % items.len() as u64) as usize;
            picked.push(items.swap_remove(at));
        }
        for item in picked {
            shell.emit(out, item);
        }
        return Ok(());
    }
    let min = args.number("random", "min")?.unwrap_or(0);
    let max = args.number("random", "max")?.unwrap_or(i64::from(i32::MAX));
    if max <= min {
        return failed("random", format!("--max ({max}) must be more than --min ({min})"));
    }
    // (As wide numbers, so the whole range of whole numbers can't overflow)
    let span = max.abs_diff(min);
    shell.emit(out, Value::Int((i128::from(min) + i128::from(next() % span)) as i64));
    Ok(())
}

/// The bytes a value stands for: a list of numbers as bytes, anything else as its text in UTF-8.
fn bytes_of(value: &Value) -> Vec<u8> {
    match value {
        Value::List(items) if items.borrow().iter().all(|i| matches!(i, Value::Int(_))) => items.borrow().iter().filter_map(Value::as_int).map(|n| n as u8).collect(),
        other => other.to_text().into_bytes(),
    }
}

fn byte_list(bytes: &[u8]) -> Value {
    Value::list(bytes.iter().map(|b| Value::Int(i64::from(*b))).collect())
}

/// `hash [-a sha256] [--file] [--bytes] [values]`: Get-FileHash ({Algorithm, Hash, Path}) with --file, else the
/// values' hash in capital hex digits (as a list of bytes with --bytes, as ComputeHash gives).
pub fn hash(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("hash", call.args, &call.bare, &["a|algorithm=", "file", "bytes", "k|key="])?;
    let key = args.value("key").map(bytes_of);
    let algorithm = args.text("algorithm").unwrap_or_else(|| "SHA256".into()).to_uppercase();
    let values: Vec<Value> = match call.input {
        Some(items) if args.rest.is_empty() => {
            // (Bytes piped one at a time are one value)
            if !args.has("file") && items.iter().all(|i| matches!(i, Value::Int(_))) { vec![Value::list(items)] } else { items }
        }
        _ => args.rest.clone(),
    };
    for value in values {
        // (A stream from [IO.File]::OpenRead is its file)
        let value = match value.field("Stream") {
            Some(path) if matches!(value, Value::Map(_)) => Value::File(std::rc::Rc::new(
                crate::value::FileInfo::read(&path_of(shell, &path)?, path.to_text()).map_err(|e| Flow::Fail(format!("hash: {e}")))?,
            )),
            _ => value,
        };
        let (data, path) = if args.has("file") || matches!(value, Value::File(_)) {
            let path = path_of(shell, &value)?;
            let data = std::fs::read(&path).map_err(|e| Flow::Fail(format!("hash: {}: {e}", path.display())))?;
            (data, Some(crate::value::path_text(&path)))
        } else {
            (bytes_of(&value), None)
        };
        let digest = match &key {
            Some(key) => crate::hash::hmac(&algorithm, key, &data),
            None => crate::hash::by_name(&algorithm, &data),
        };
        let Some(digest) = digest else {
            return failed("hash", format!("no algorithm '{algorithm}' (SHA256, SHA512, SHA384, SHA1 or MD5)"));
        };
        if args.has("bytes") {
            shell.emit(out, byte_list(&digest));
        } else if let Some(path) = path {
            let mut map = Map::new();
            map.insert("Algorithm", Value::Str(algorithm.clone()));
            map.insert("Hash", Value::Str(crate::hash::hex(&digest, true)));
            map.insert("Path", Value::Str(path));
            shell.emit(out, Value::map(map));
        } else {
            shell.emit(out, Value::Str(crate::hash::hex(&digest, true)));
        }
    }
    Ok(())
}

/// `base64 [-d] [--bytes] [value]`: text (or a list of bytes) as Base64, or with -d Base64 back as text (or bytes).
pub fn base64(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("base64", call.args, &call.bare, &["d|decode", "bytes"])?;
    let value = match (call.input, args.rest.first()) {
        (_, Some(v)) => v.clone(),
        (Some(items), None) if items.len() == 1 => items.into_iter().next().expect("one"),
        (Some(items), None) => Value::list(items),
        (None, None) => return failed("base64", "needs a value"),
    };
    if args.has("decode") {
        let Some(bytes) = crate::hash::from_base64(&value.to_text()) else { return failed("base64", "that isn't Base64") };
        shell.emit(out, if args.has("bytes") { byte_list(&bytes) } else { Value::Str(String::from_utf8_lossy(&bytes).into_owned()) });
    } else {
        shell.emit(out, Value::Str(crate::hash::base64(&bytes_of(&value))));
    }
    Ok(())
}

/// `bytes [-d] [--encoding utf8|ascii|unicode] [value]`: text as its bytes (a list of numbers), or with -d bytes as
/// text, as [Text.Encoding]::UTF8.GetBytes and GetString.
pub fn bytes(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("bytes", call.args, &call.bare, &["d|decode", "e|encoding=", "int32", "int64"])?;
    // (A whole number's bytes, least first, as .NET's BitConverter gives them on these computers, and back)
    let size = if args.has("int32") { Some(4) } else if args.has("int64") { Some(8) } else { None };
    if let Some(size) = size {
        let value = args.rest.first().cloned().or_else(|| call.input.clone().map(Value::list)).unwrap_or(Value::Null);
        if args.has("decode") {
            let data = bytes_of(&value);
            let mut buffer = [0u8; 8];
            for (i, b) in data.iter().take(size).enumerate() {
                buffer[i] = *b;
            }
            let n = if size == 4 { i64::from(i32::from_le_bytes([buffer[0], buffer[1], buffer[2], buffer[3]])) } else { i64::from_le_bytes(buffer) };
            shell.emit(out, Value::Int(n));
        } else {
            let Some(n) = value.as_int() else { return failed("bytes", format!("'{}' isn't a whole number", value.to_text())) };
            let data: Vec<u8> = if size == 4 { (n as i32).to_le_bytes().to_vec() } else { n.to_le_bytes().to_vec() };
            shell.emit(out, byte_list(&data));
        }
        return Ok(());
    }
    let encoding = args.text("encoding").unwrap_or_else(|| "utf8".into()).to_lowercase().replace('-', "");
    let value = match (call.input, args.rest.first()) {
        (_, Some(v)) => v.clone(),
        (Some(items), None) => Value::list(items),
        (None, None) => return failed("bytes", "needs a value"),
    };
    if args.has("decode") {
        let data = bytes_of(&value);
        let text = match encoding.as_str() {
            "unicode" | "utf16" => String::from_utf16_lossy(&data.chunks(2).map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect::<Vec<_>>()),
            _ => String::from_utf8_lossy(&data).into_owned(),
        };
        shell.emit(out, Value::Str(text));
        return Ok(());
    }
    let text = value.to_text();
    let data: Vec<u8> = match encoding.as_str() {
        "ascii" => text.chars().map(|c| if c.is_ascii() { c as u8 } else { b'?' }).collect(),
        "unicode" | "utf16" => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        "utf8" | "default" => text.into_bytes(),
        other => return failed("bytes", format!("no encoding '{other}' (utf8, ascii or unicode)")),
    };
    shell.emit(out, byte_list(&data));
    Ok(())
}

/// `url-encode [text]`: text with all but letters, digits and `-_.~` written as %XX, as [Uri]::EscapeDataString.
pub fn url_encode(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in subjects(call.input, call.args) {
        let mut text = String::new();
        for b in value.to_text().bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                text.push(b as char);
            } else {
                text.push_str(&format!("%{b:02X}"));
            }
        }
        shell.emit(out, Value::Str(text));
    }
    Ok(())
}

/// `url-decode [text]`: %XX (and + as a space) read back, as [Uri]::UnescapeDataString and UrlDecode.
pub fn url_decode(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in subjects(call.input, call.args) {
        let text = value.to_text();
        let bytes = text.as_bytes();
        let mut decoded = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            // (The two digits read as bytes, so a character of several bytes after a % can't be cut)
            let hex = |b: u8| char::from(b).to_digit(16);
            match bytes[i] {
                b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    (Some(high), Some(low)) => {
                        decoded.push((high * 16 + low) as u8);
                        i += 3;
                        continue;
                    }
                    _ => decoded.push(b'%'),
                },
                b'+' => decoded.push(b' '),
                b => decoded.push(b),
            }
            i += 1;
        }
        shell.emit(out, Value::Str(String::from_utf8_lossy(&decoded).into_owned()));
    }
    Ok(())
}

/// The list in a variable, named by the first argument, and the rest of the arguments. The changed list is put back
/// with `change_var`, in place of the items there, so every copy holding the collection sees the change.
fn var_list(shell: &Shell, name: &str, args: &[Value]) -> Res<(String, Vec<Value>)> {
    let Some(var) = args.first().map(Value::to_text) else { return failed(name, "needs a variable's name") };
    let var = var.trim_start_matches('$').to_string();
    let list = shell.get_var(&var).into_items();
    Ok((var, list))
}

/// `var-set name [keys...] = value`, `var-set name [keys...] += value`: sets the variable where it is (or its part
/// the keys and indexes name, as `$name.key[0]`), or adds to it, changing a list or map in place, as a .NET
/// collection's Add, Clear and the like change it for every scope holding it; `=` with a list or map puts its items
/// in place of the ones there.
pub fn var_set(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let [name, path @ .., op, value] = call.args.as_slice() else { return failed("var-set", "needs a variable's name, = or +=, and a value") };
    let op = match op.to_text().as_str() {
        "=" => crate::ast::AssignOp::Set,
        "+=" => crate::ast::AssignOp::Add,
        other => return failed("var-set", format!("no operator '{other}': = or +=")),
    };
    shell.change_var(name.to_text().trim_start_matches('$'), path, op, value.clone())
}

/// `var-shift name`: the first item of the list in a variable, taken from it (a queue's Dequeue).
pub fn var_shift(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let (var, mut list) = var_list(shell, "var-shift", &call.args)?;
    if list.is_empty() {
        return failed("var-shift", format!("${var} is empty"));
    }
    let first = list.remove(0);
    shell.change_var(&var, &[], crate::ast::AssignOp::Set, Value::list(list))?;
    shell.emit(out, first);
    Ok(())
}

/// `var-pop name`: the last item of the list in a variable, taken from it (a stack's Pop).
pub fn var_pop(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let (var, mut list) = var_list(shell, "var-pop", &call.args)?;
    let Some(last) = list.pop() else { return failed("var-pop", format!("${var} is empty")) };
    shell.change_var(&var, &[], crate::ast::AssignOp::Set, Value::list(list))?;
    shell.emit(out, last);
    Ok(())
}

/// `var-add-unique [-i] name value`: adds the value to the list in a variable unless it's there (ignoring case
/// with -i), outputting whether it was added, as a HashSet's Add.
pub fn var_add_unique(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("var-add-unique", call.args, &call.bare, &["i|ignore-case"])?;
    let (var, mut list) = var_list(shell, "var-add-unique", &args.rest)?;
    let Some(value) = args.rest.get(1).cloned() else { return failed("var-add-unique", "needs the value to add") };
    let same = |a: &Value| if args.has("ignore-case") { a.to_text().to_lowercase() == value.to_text().to_lowercase() } else { crate::value::equals_as_operator(a, &value) };
    let added = !list.iter().any(same);
    if added {
        list.push(value);
    }
    shell.change_var(&var, &[], crate::ast::AssignOp::Set, Value::list(list))?;
    shell.emit(out, Value::Bool(added));
    Ok(())
}

/// `var-remove [-a] [-i] name value`: takes the value's first copy (every copy with -a) from the list in a variable,
/// outputting whether one was there, as a List's or HashSet's Remove.
pub fn var_remove(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("var-remove", call.args, &call.bare, &["a|all", "i|ignore-case"])?;
    let (var, mut list) = var_list(shell, "var-remove", &args.rest)?;
    let Some(value) = args.rest.get(1).cloned() else { return failed("var-remove", "needs the value to take out") };
    let same = |a: &Value| if args.has("ignore-case") { a.to_text().to_lowercase() == value.to_text().to_lowercase() } else { crate::value::equals_as_operator(a, &value) };
    let before = list.len();
    if args.has("all") {
        list.retain(|a| !same(a));
    } else if let Some(at) = list.iter().position(same) {
        list.remove(at);
    }
    let removed = list.len() != before;
    shell.change_var(&var, &[], crate::ast::AssignOp::Set, Value::list(list))?;
    shell.emit(out, Value::Bool(removed));
    Ok(())
}

/// `date [-u] [--format text] [--parse text] [--unix]`: the time now (or a date read from text) as a date value,
/// in local time (UTC with -u); `--format` writes it with .NET's format (`yyyy-MM-dd`), or strftime's with `%`.
pub fn date(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("date", call.args, &call.bare, &["f|format=", "unix", "u|utc", "p|parse="])?;
    let given = args.value("parse").or(args.rest.first()).cloned().or_else(|| call.input.and_then(|i| i.into_iter().next()));
    // (--unix with a number reads the date from it; with none it gives the date as one)
    let unix_number = match &given {
        Some(Value::Int(n)) if args.has("unix") => Some(*n),
        Some(Value::Str(text)) if args.has("unix") => text.trim().parse::<i64>().ok(),
        _ => None,
    };
    let mut date = match given {
        Some(Value::Date(d)) => d,
        // (With --unix a whole number, as a value or written as text, is seconds since 1970)
        Some(value) if unix_number.is_some() => match unix_number.and_then(|n| n.checked_mul(1000)) {
            Some(ms) => shell.date_at(ms),
            None => return super::failed_conversion("date", format!("'{}' is too far from 1970 to be a date", value.to_text())),
        },
        Some(value) => {
            let system = shell.system.clone();
            match crate::clock::parse(&value.to_text(), move |s| system.local_offset(s)) {
                Some(d) => d,
                None => {
                    let reason = super::dotnet::date_failure(&value.to_text());
                    return super::failed_cast("date", &value, "System.DateTime", &reason, format!("'{}' isn't a date it can read", value.to_text()));
                }
            }
        }
        None => shell.now(),
    };
    if args.has("utc") {
        date = crate::clock::Date::utc(date.ms);
    }
    let value = match args.text("format") {
        Some(format) if format.contains('%') => Value::Str(date.strftime(&format)),
        Some(format) => Value::Str(date.format(&format)),
        None if args.has("unix") && unix_number.is_none() => Value::Int(date.ms.div_euclid(1000)),
        None => Value::Date(date),
    };
    shell.emit(out, value);
    Ok(())
}

/// `date-add [--years n] [--months n] [--days n] [--hours n] [--minutes n] [--seconds n] [--ms n] [date]`: a date
/// moved on (back with negative numbers), as DateTime's AddDays and the like.
pub fn date_add(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("date-add", call.args, &call.bare, &["years=", "months=", "days=", "hours=", "minutes=", "seconds=", "ms|milliseconds="])?;
    let number = |key: &str| -> Res<f64> {
        match args.value(key) {
            None => Ok(0.0),
            Some(v) => v.as_number().map(|n| n.as_f64()).ok_or_else(|| Flow::Fail(format!("date-add: --{key} needs a number"))),
        }
    };
    let months = number("years")? * 12.0 + number("months")?;
    let seconds = number("days")? * 86_400.0 + number("hours")? * 3600.0 + number("minutes")? * 60.0 + number("seconds")? + number("ms")? / 1000.0;
    let dates = subjects(call.input, args.rest.clone());
    let dates = if dates.is_empty() { vec![Value::Date(shell.now())] } else { dates };
    for value in dates {
        let date = match value {
            Value::Date(d) => d,
            other => {
                let system = shell.system.clone();
                crate::clock::parse(&other.to_text(), move |s| system.local_offset(s))
                    .ok_or_else(|| Flow::Fail(format!("date-add: '{}' isn't a date", other.to_text())))?
            }
        };
        // (Past .NET's DateTime, years 1 to 9999, it fails as AddDays and AddMonths do, rather than overflowing)
        let out_of_range = || Flow::Fail("date-add: the date would be outside the years 1 to 9999".into());
        let step = (seconds * 1000.0).round();
        if !months.is_finite() || months.abs() > 12.0 * 10_000.0 || !step.is_finite() || step.abs() > 4e14 {
            return Err(out_of_range());
        }
        let system = shell.system.clone();
        let moved = if months != 0.0 { date.checked_add_months(months.trunc() as i64, move |s| system.local_offset(s)).ok_or_else(out_of_range)? } else { date };
        let ms = moved.checked_add_ms(step as i64).ok_or_else(out_of_range)?;
        shell.emit(out, Value::Date(shell.date_at(ms)));
    }
    Ok(())
}

/// `date-set [--year n] [--month n] [--day n] [--hour n] [--minute n] [--second n] [--ms n] [date]`: a date with
/// those parts of its local time changed, as Get-Date -Year 2026 -Hour 0 and the like.
pub fn date_set(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("date-set", call.args, &call.bare, &["year=", "month=", "day=", "hour=", "minute=", "second=", "ms|millisecond="])?;
    let dates = subjects(call.input, args.rest.clone());
    let dates = if dates.is_empty() { vec![Value::Date(shell.now())] } else { dates };
    for value in dates {
        let Value::Date(date) = value else { return failed("date-set", format!("'{}' isn't a date", value.to_text())) };
        let p = date.parts();
        let get = |key: &str, now: i64| -> Res<i64> { Ok(args.number("date-set", key)?.unwrap_or(now)) };
        let (year, month, day) = (get("year", p.year)?, get("month", i64::from(p.month))?, get("day", i64::from(p.day))?);
        let (hour, minute, second, ms) = (get("hour", i64::from(p.hour))?, get("minute", i64::from(p.minute))?, get("second", i64::from(p.second))?, get("ms", i64::from(p.ms))?);
        // (A day the month hasn't, such as February 31, is out of range, as .NET's DateTime says)
        let month_days = if (1..=12).contains(&month) { i64::from(crate::clock::days_in_month(year, month as u32)) } else { 0 };
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=month_days).contains(&day) || !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) || !(0..1000).contains(&ms) {
            return failed("date-set", "a part is out of its range");
        }
        let local = crate::clock::days_from_civil(year, month as u32, day as u32) * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1000 + ms;
        let system = shell.system.clone();
        shell.emit(out, Value::Date(crate::clock::from_local(local, move |s| system.local_offset(s))));
    }
    Ok(())
}

/// `span [--days n] [--hours n] [--minutes n] [--seconds n] [--ms n] [text]`: a length of time, as New-TimeSpan
/// and [TimeSpan]::FromSeconds, or read from text as .NET writes one (`01:30:00`).
pub fn span(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("span", call.args, &call.bare, &["days=", "hours=", "minutes=", "seconds=", "ms|milliseconds="])?;
    if let Some(value) = args.rest.first() {
        let seconds = match value {
            Value::Span(s) => *s,
            other => match crate::clock::parse_span(&other.to_text()) {
                Some(s) => s,
                None => return super::failed_conversion("span", format!("'{}' isn't a length of time", other.to_text())),
            },
        };
        shell.emit(out, Value::Span(seconds));
        return Ok(());
    }
    let mut seconds = 0.0;
    for (key, unit) in [("days", 86_400.0), ("hours", 3600.0), ("minutes", 60.0), ("seconds", 1.0), ("ms", 0.001)] {
        if let Some(v) = args.value(key) {
            seconds += v.as_number().map(|n| n.as_f64()).ok_or_else(|| Flow::Fail(format!("span: --{key} needs a number")))? * unit;
        }
    }
    shell.emit(out, Value::Span(seconds));
    Ok(())
}

/// `is-type value type`: whether a value is of a PowerShell type: string, int (long, double and the other
/// numbers), bool, array (object[], byte[] ...), hashtable (pscustomobject), datetime, timespan, version, scriptblock.
pub fn is_type(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let [value, ty] = call.args.as_slice() else { return failed("is-type", "needs a value and a type") };
    let ty = ty.to_text().to_lowercase();
    let ty = ty.trim_start_matches("system.");
    let found = match ty {
        "string" | "char" => matches!(value, Value::Str(_)),
        "int" | "int32" | "long" | "int64" | "byte" | "int16" | "uint32" | "uint64" => matches!(value, Value::Int(_)),
        "double" | "float" | "single" | "decimal" => matches!(value, Value::Float(_)),
        "valuetype" => matches!(value, Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Date(_) | Value::Span(_)),
        "bool" | "boolean" | "switch" => matches!(value, Value::Bool(_)),
        // (An array is a list that isn't another collection; a collection is its own type)
        "array" | "object[]" | "string[]" | "int[]" => matches!(value, Value::List(items) if items.borrow().kind.as_deref().is_none_or(|k| k.ends_with("[]"))),
        "collections.ienumerable" | "collections.icollection" | "collections.ilist" => matches!(value, Value::List(_)),
        other if crate::value::collection_type(other).is_some() => {
            let wanted = crate::value::collection_type(other).unwrap_or_default();
            matches!(value, Value::List(items) if items.borrow().kind.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(&wanted)))
        }
        "byte[]" => matches!(value, Value::List(items) if items.borrow().iter().all(|i| matches!(i, Value::Int(n) if (0..256).contains(n)))),
        // (A hashtable, an ordered dictionary and an object are each their own type)
        "hashtable" => matches!(value, Value::Map(map) if matches!(map.borrow().1, crate::value::MapKind::Table | crate::value::MapKind::Splat)),
        "collections.specialized.ordereddictionary" => matches!(value, Value::Map(map) if map.borrow().1 == crate::value::MapKind::Ordered),
        "collections.idictionary" => matches!(value, Value::Map(map) if map.borrow().1.is_table()),
        "pscustomobject" => matches!(value, Value::Map(map) if map.borrow().1 == crate::value::MapKind::Object),
        "psobject" => matches!(value, Value::Map(_)),
        "datetime" => matches!(value, Value::Date(_)),
        "timespan" => matches!(value, Value::Span(_)),
        "version" => matches!(value, Value::Version(_)),
        "scriptblock" => matches!(value, Value::Block(_)),
        "io.fileinfo" => matches!(value, Value::File(f) if f.kind != crate::value::FileKind::Dir),
        "io.directoryinfo" => matches!(value, Value::File(f) if f.kind == crate::value::FileKind::Dir),
        "io.filesysteminfo" => matches!(value, Value::File(_)),
        "object" => !matches!(value, Value::Null),
        // (A stream's records, which a merged stream (`*>&1`) gives in PowerShell, come as their text here: no value
        // is one)
        "management.automation.errorrecord" | "management.automation.remoteexception" | "management.automation.warningrecord" | "management.automation.informationrecord" | "management.automation.verboserecord" | "management.automation.debugrecord" => false,
        other => return failed("is-type", format!("no type '{other}' it knows")),
    };
    shell.emit(out, Value::Bool(found));
    Ok(())
}

/// `type-name [--full] value`: the .NET type a PowerShell value would be: String, Int64, Double, Boolean,
/// Object[], Hashtable, DateTime, TimeSpan, Version, FileInfo, DirectoryInfo, ScriptBlock.
pub fn type_name(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("type-name", call.args, &call.bare, &["full"])?;
    let Some(value) = args.rest.first() else { return failed("type-name", "needs a value") };
    let (space, name) = match value {
        Value::Null => return failed("type-name", "null has no type"),
        Value::Str(_) => ("System", "String"),
        Value::Int(n) if i32::try_from(*n).is_ok() => ("System", "Int32"),
        Value::Int(_) => ("System", "Int64"),
        Value::Float(_) => ("System", "Double"),
        Value::Bool(_) => ("System", "Boolean"),
        // (A collection by its own type: ``List`1`` in ``System.Collections.Generic``, as .NET names a generic one)
        Value::List(items) => {
            let full = items.borrow().type_name().to_string();
            let base = full.split('[').next().unwrap_or(&full).to_string();
            let (space, name) = base.rsplit_once('.').map(|(s, n)| (s.to_string(), n.to_string())).unwrap_or_default();
            let name = if full.ends_with("[]") { format!("{name}[]") } else { name };
            shell.emit(out, Value::Str(if args.has("full") { full } else if space.is_empty() { base } else { name }));
            return Ok(());
        }
        Value::Map(map) => {
            let full = map.borrow().1.type_name();
            full.rsplit_once('.').unwrap_or(("", full))
        }
        Value::Date(_) => ("System", "DateTime"),
        Value::Span(_) => ("System", "TimeSpan"),
        Value::Version(_) => ("System", "Version"),
        Value::Block(_) => ("System.Management.Automation", "ScriptBlock"),
        Value::File(f) if f.kind == crate::value::FileKind::Dir => ("System.IO", "DirectoryInfo"),
        Value::File(_) => ("System.IO", "FileInfo"),
    };
    shell.emit(out, Value::Str(if args.has("full") { format!("{space}.{name}") } else { name.to_string() }));
    Ok(())
}

/// `bits and|or|xor|shl|shr|not a [b]`: whole numbers' bits, as PowerShell's -band, -bor, -bxor, -shl, -shr and -bnot.
pub fn bits(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = call.args.into_iter();
    let Some(op) = args.next().map(|v| v.to_text()) else { return failed("bits", "needs and, or, xor, shl, shr or not") };
    let numbers: Vec<i64> = args.map(|v| v.as_int().ok_or_else(|| Flow::Fail(format!("bits: '{}' isn't a whole number", v.to_text())))).collect::<Res<_>>()?;
    let n = |i: usize| numbers.get(i).copied().ok_or_else(|| Flow::Fail(format!("bits: {op} needs {} numbers", if op == "not" { 1 } else { 2 })));
    let value = match op.as_str() {
        "and" => n(0)? & n(1)?,
        "or" => n(0)? | n(1)?,
        "xor" => n(0)? ^ n(1)?,
        "shl" => n(0)?.wrapping_shl(n(1)? as u32),
        "shr" => n(0)?.wrapping_shr(n(1)? as u32),
        "not" => !n(0)?,
        other => return failed("bits", format!("no '{other}': and, or, xor, shl, shr or not")),
    };
    shell.emit(out, Value::Int(value));
    Ok(())
}

/// `clone [value]`: a list or map as a new one holding the same items (a shallow copy, as .NET's Clone and a
/// collection's ToArray give), which a translated script can change without changing the one it came from; any other
/// value as it is.
pub fn clone(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("clone", call.args, &call.bare, &["to-array", "names="])?;
    let value = match (args.rest.first().cloned(), call.input) {
        (Some(value), _) => value,
        (None, Some(items)) => crate::shell::collapse(items),
        (None, None) => Value::Null,
    };
    // (A map's keys written as these names are, in any case: a translated script's $PSBoundParameters, whose own names
    // are in small letters)
    if let (Some(names), Value::Map(map)) = (args.value("names"), &value) {
        let names: Vec<String> = names.clone().into_items().iter().map(Value::to_text).collect();
        let mut map = map.borrow().clone();
        for (key, _) in &mut map.0 {
            if let Some(name) = names.iter().find(|name| name.to_lowercase() == key.to_lowercase()) {
                key.clone_from(name);
            }
        }
        shell.emit(out, Value::map(map));
        return Ok(());
    }
    // (An ordered dictionary has no Clone in .NET: calling it fails, as PowerShell's method call does)
    if let Value::Map(map) = &value
        && map.borrow().1 == crate::value::MapKind::Ordered
    {
        let message = format!("Method invocation failed because [{}] does not contain a method named 'Clone'.", crate::value::MapKind::Ordered.type_name());
        if shell.stops_at_errors() {
            return Err(Flow::Error(message));
        }
        shell.write_err(&message);
        shell.status = 1;
        return Ok(());
    }
    shell.emit(out, match value {
        // (A collection's ToArray: an array of its items, typed by its items' type, as `Int32[]` of a List[int])
        Value::List(items) if args.has("to-array") => {
            let items = items.borrow();
            let element = items.kind.as_deref().and_then(|k| k.split_once("`1[")).map(|(_, rest)| format!("{}[]", &rest[..rest.len() - 1]));
            match element {
                Some(array) => Value::collection(items.to_vec(), &array),
                None => Value::list(items.to_vec()),
            }
        }
        Value::List(items) => Value::List(crate::value::shared(items.borrow().clone())),
        Value::Map(map) => Value::map(map.borrow().clone()),
        other => other,
    });
    Ok(())
}

/// `ref-make name`, `ref-get ref`, `ref-set ref value`: a variable passed by its name, as PowerShell's [ref] passes
/// one, read and set through it where it is.
pub fn ref_make(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let Some(name) = call.args.first().map(Value::to_text) else { return failed("ref-make", "needs a variable's name") };
    // (The scope it's in now, so a function with a variable of the same name reaches the caller's)
    let scope = shell.scope_of(&name);
    let mut map = Map::new();
    map.insert("Ref", Value::Str(name));
    map.insert("Scope", Value::Int(scope as i64));
    shell.emit(out, Value::map(map));
    Ok(())
}

/// A reference's variable and its scope, when the value is a reference.
fn reference(value: Option<&Value>) -> Option<(String, usize)> {
    let Some(Value::Map(map)) = value else { return None };
    match (map.borrow().get("Ref"), map.borrow().get("Scope"), map.borrow().0.len()) {
        (Some(Value::Str(name)), Some(Value::Int(scope)), 2) => Some((name.clone(), *scope as usize)),
        _ => None,
    }
}

/// (A value that isn't a reference is itself, so a function taking either reads it the same)
pub fn ref_get(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let value = match reference(call.args.first()) {
        Some((name, scope)) => shell.get_in(scope, &name),
        None => call.args.first().cloned().unwrap_or(Value::Null),
    };
    shell.emit(out, value);
    Ok(())
}

/// (Setting through a value that isn't a reference changes nothing, as a value given in place of a variable)
pub fn ref_set(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    if let Some((name, scope)) = reference(call.args.first()) {
        shell.set_in(scope, &name, call.args.get(1).cloned().unwrap_or(Value::Null));
    }
    Ok(())
}

/// `version [text]`: a version (`1.2.3`), which compares number by number and has Major, Minor, Build and Revision.
pub fn version(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in subjects(call.input, call.args) {
        let numbers = match &value {
            Value::Version(v) => v.clone(),
            other => match crate::value::parse_version(&other.to_text()) {
                Some(v) => v,
                None => {
                    // (.NET's reason: too few or many parts, else the part that isn't a number)
                    let text = other.to_text();
                    let parts: Vec<&str> = text.trim().split('.').collect();
                    let reason = match parts.iter().find(|p| p.parse::<u32>().is_err()) {
                        _ if !(2..=4).contains(&parts.len()) => "Version string portion was too short or too long. (Parameter 'input')".to_string(),
                        Some(bad) => format!("The input string '{bad}' was not in a correct format."),
                        None => "Version string portion was too short or too long. (Parameter 'input')".to_string(),
                    };
                    return super::failed_cast("version", other, "System.Version", &reason, format!("'{text}' isn't a version"));
                }
            },
        };
        shell.emit(out, Value::Version(numbers));
    }
    Ok(())
}

#[cfg(test)]
#[path = "data_tests.rs"]
mod tests;
