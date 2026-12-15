//! Text: echo, print, format, split, join, trim, replace, JSON and the like.

use super::{Args, Call, failed};
use crate::shell::{Flow, Out, Res, Shell, collapse};
use crate::value::{Value, float_text};

/// The parameters and the texts a text command works on: the input when piped, else its last argument.
fn split_subjects(name: &str, input: Option<Vec<Value>>, mut rest: Vec<Value>, params: usize) -> Res<(Vec<Value>, Vec<Value>)> {
    if let Some(items) = input {
        return Ok((rest, items));
    }
    if rest.len() <= params {
        return failed(name, "needs text, as an argument or piped to it");
    }
    let subject = rest.pop().expect("one");
    Ok((rest, subject.into_items()))
}

pub fn echo(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    match (call.args.len(), call.input) {
        (0, Some(items)) => items.into_iter().for_each(|item| shell.emit(out, item)),
        (0, None) => shell.emit(out, Value::Str(String::new())),
        (1, _) => {
            let value = call.args.into_iter().next().expect("one");
            shell.emit(out, value);
        }
        _ => {
            let text = call.args.iter().map(Value::to_text).collect::<Vec<_>>().join(" ");
            shell.emit(out, Value::Str(text));
        }
    }
    Ok(())
}

/// The terminal's code for a color, by its PowerShell name or its usual one.
fn color_code(name: &str) -> Option<u8> {
    Some(match name.to_lowercase().as_str() {
        "black" => 30,
        "darkred" => 31,
        "darkgreen" => 32,
        "darkyellow" => 33,
        "darkblue" => 34,
        "darkmagenta" => 35,
        "darkcyan" => 36,
        "gray" | "grey" => 37,
        "darkgray" | "darkgrey" => 90,
        "red" => 91,
        "green" => 92,
        "yellow" => 93,
        "blue" => 94,
        "magenta" => 95,
        "cyan" => 96,
        "white" => 97,
        _ => return None,
    })
}

/// Text in the color and background given, or plain where colors aren't seen (a file, as PowerShell's Write-Host).
fn colored(shell: &Shell, name: &str, args: &Args, text: String) -> Res<String> {
    let mut codes = Vec::new();
    if let Some(color) = args.text("color") {
        codes.push(color_code(&color).ok_or_else(|| Flow::Fail(format!("{name}: no color '{color}'")))?);
    }
    if let Some(color) = args.text("background") {
        codes.push(color_code(&color).ok_or_else(|| Flow::Fail(format!("{name}: no color '{color}'")))? + 10);
    }
    if codes.is_empty() || !shell.prints_color(name == "eprint") {
        return Ok(text);
    }
    let codes = codes.iter().map(u8::to_string).collect::<Vec<_>>().join(";");
    Ok(format!("\x1b[{codes}m{text}\x1b[0m"))
}

/// A warning's line, as PowerShell writes one: `WARNING: ` and the text, in its warning colors unless output is plain
/// (`$PSStyle.OutputRendering = 'PlainText'`, or a shell showing no colors).
pub fn warning_text(shell: &Shell, text: &str) -> String {
    if shell.ps_format.plain { format!("WARNING: {text}") } else { format!("\x1b[33;1mWARNING: {text}\x1b[0m") }
}

/// A value given to Write-Host, as it writes one: a list's items each in turn, a hashtable's entries as `[key, value]`,
/// anything else as its text (a list or map holding itself written once).
fn host_text(value: &Value) -> String {
    let Some(_walking) = crate::value::walk_into("host", value) else { return value.member_text() };
    match value {
        Value::List(items) => items.borrow().iter().map(host_text).collect::<Vec<_>>().join(" "),
        Value::Map(map) if map.borrow().1.is_table() && map.borrow().get("ToString").is_none() => {
            map.borrow().0.iter().map(|(k, v)| format!("[{k}, {}]", v.member_text())).collect::<Vec<_>>().join(" ")
        }
        other => other.to_text(),
    }
}

fn print_text(shell: &Shell, name: &str, call: Call) -> Res<(String, Args)> {
    let args = Args::parse(name, call.args, &call.bare, &["c|color|foregroundcolor=", "b|background|backgroundcolor=", "n|no-newline|nonewline", "warning"])?;
    let text = if args.rest.is_empty() {
        call.input.unwrap_or_default().iter().map(Value::to_text).collect::<Vec<_>>().join(" ")
    } else if crate::value::powershell_text() {
        args.rest.iter().map(host_text).collect::<Vec<_>>().join(" ")
    } else {
        args.rest.iter().map(Value::to_text).collect::<Vec<_>>().join(" ")
    };
    // (A warning, as Write-Warning writes one: in PowerShell's warning colors)
    let mut text = if args.has("warning") { warning_text(shell, &text) } else { colored(shell, name, &args, text)? };
    if !args.has("no-newline") {
        text.push('\n');
    }
    Ok((text, args))
}

pub fn print(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let (text, _) = print_text(shell, "print", call)?;
    shell.write_out(&text);
    Ok(())
}

pub fn eprint(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let (text, _) = print_text(shell, "eprint", call)?;
    shell.write_err_raw(&text);
    Ok(())
}

pub fn format(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = call.args.into_iter();
    let Some(template) = args.next() else { return failed("format", "needs a template") };
    // (A null given is one value, written as nothing, as PowerShell's `"{0}" -f $null` writes it)
    let values: Vec<Value> = args.flat_map(|v| if matches!(v, Value::Null) { vec![Value::Null] } else { v.into_items() }).collect();
    let text = match composite(&template.to_text(), &values) {
        Ok(text) => text,
        // (A translated script's -f fails as PowerShell's does, with .NET's reason)
        Err(e) if crate::value::powershell_text() => {
            let reason = match e.as_str() {
                _ if e.starts_with("has {") => "Index (zero based) must be greater than or equal to zero and less than the size of the argument list.",
                "Format specifier was invalid." => "Format specifier was invalid.",
                _ => "Input string was not in a correct format.",
            };
            return Err(Flow::Error(format!("Error formatting a string: {reason}.")));
        }
        Err(e) => return Err(Flow::Fail(format!("format: {e}"))),
    };
    shell.emit(out, Value::Str(text));
    Ok(())
}

/// .NET's composite formatting: `{index[,alignment][:format]}`, with `{{` and `}}` for braces.
pub fn composite(template: &str, values: &[Value]) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '{' => {
                let mut item = String::new();
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                    item.push(c);
                }
                let (head, spec) = item.split_once(':').map(|(h, s)| (h, Some(s))).unwrap_or((item.as_str(), None));
                let (index, align) = head.split_once(',').map(|(i, a)| (i, Some(a))).unwrap_or((head, None));
                let index: usize = index.trim().parse().map_err(|_| format!("'{{{item}}}' needs a number"))?;
                let value = values.get(index).ok_or_else(|| format!("has {{{index}}} but only {} values", values.len()))?;
                let text = format_value(value, spec.unwrap_or(""))?;
                let width: i64 = match align {
                    Some(a) => a.trim().parse().map_err(|_| format!("'{{{item}}}' has an alignment that isn't a number"))?,
                    None => 0,
                };
                // (As .NET refuses one of a million or more, which would otherwise be that many spaces)
                if width.unsigned_abs() >= MOST_WIDTH {
                    return Err(format!("'{{{item}}}' has an alignment of {MOST_WIDTH} or more"));
                }
                let pad = (width.unsigned_abs() as usize).saturating_sub(text.chars().count());
                if width > 0 {
                    out.push_str(&" ".repeat(pad));
                    out.push_str(&text);
                } else {
                    out.push_str(&text);
                    out.push_str(&" ".repeat(pad));
                }
            }
            c => out.push(c),
        }
    }
    Ok(out)
}

/// The widest alignment and the most digits a format may ask for: more would be text of that many characters, which
/// a script's format string (or a value given as one) could make as large as memory.
const MOST_WIDTH: u64 = 1_000_000;

/// A value by a .NET format: N2 (with thousands), F2, D4, X, P1, E2, or 0.00.
/// Why .NET can't format a value with a format: a number's single letter that isn't a standard format (or D and X of
/// a fraction), a date's single character that isn't one.
fn bad_format(value: &Value, spec: &str) -> Option<&'static str> {
    let mut chars = spec.chars();
    let first = chars.next()?;
    let rest: String = chars.collect();
    match value {
        Value::Date(_) => (spec.chars().count() == 1 && !"dDfFgGmMoOrRstTuUyY".contains(first)).then_some("Input string was not in a correct format."),
        Value::Int(_) | Value::Float(_) => {
            let standard = first.is_ascii_alphabetic() && (rest.is_empty() || rest.chars().all(|c| c.is_ascii_digit()));
            let known = match value {
                Value::Int(_) => "cCdDeEfFgGnNpPrRxXbB".contains(first),
                _ => "cCeEfFgGnNpPrR".contains(first),
            };
            (standard && !known).then_some("Format specifier was invalid.")
        }
        _ => None,
    }
}

fn format_value(value: &Value, spec: &str) -> Result<String, String> {
    // (A translated script's format .NET can't read fails as its ToString throws)
    if crate::value::powershell_text()
        && let Some(reason) = bad_format(value, spec)
    {
        return Err(reason.into());
    }
    match value {
        Value::Date(date) => return Ok(date.format(spec)),
        Value::Span(secs) if spec.is_empty() || spec == "c" => return Ok(crate::clock::span_text(*secs)),
        Value::Span(secs) => return Ok(span_format(*secs, spec)),
        _ => {}
    }
    let Some(number) = value.as_number().filter(|_| !spec.is_empty()) else { return Ok(value.to_text()) };
    let n = number.as_f64();
    // (Whatever the format, as .NET writes them)
    if !n.is_finite() {
        return Ok(crate::value::powershell_float(n));
    }
    let kind = spec.chars().next().unwrap_or('G');
    let digits: Option<usize> = spec[kind.len_utf8()..].parse().ok();
    if digits.is_some_and(|d| d as u64 >= MOST_WIDTH) {
        return Err(format!("the format '{spec}' asks for {MOST_WIDTH} digits or more"));
    }
    // (A whole number that fits in 32 bits is .NET's Int32, as PowerShell reads it, so -1 is FFFFFFFF)
    let whole = n as i64;
    let hex_of = if i32::try_from(whole).is_ok() { i64::from(whole as i32 as u32) } else { whole };
    Ok(match kind.to_ascii_uppercase() {
        'N' => thousands(&fixed(n, digits.unwrap_or(2), true)),
        'F' => fixed(n, digits.unwrap_or(2), true),
        'D' => format!("{:0width$}", whole, width = digits.unwrap_or(0)),
        'X' if kind == 'x' => format!("{:0width$x}", hex_of, width = digits.unwrap_or(0)),
        'X' => format!("{:0width$X}", hex_of, width = digits.unwrap_or(0)),
        // (As PowerShell writes it in English: no space before the sign)
        'P' => format!("{}%", thousands(&fixed(n * 100.0, digits.unwrap_or(2), true))),
        'E' => exponent(n, digits.unwrap_or(6), kind),
        // (As PowerShell writes it in English: $1,234.50)
        'C' => {
            let text = thousands(&fixed(n.abs(), digits.unwrap_or(2), true));
            if n < 0.0 { format!("-${text}") } else { format!("${text}") }
        }
        _ if spec.starts_with('0') || spec.starts_with('#') => {
            // (After the point a 0 is a digit always written, a # one written when it isn't a last 0)
            let after = spec.split_once('.').map(|(_, d)| d).unwrap_or_default();
            let decimals = after.len();
            let required = after.chars().filter(|c| *c == '0').count();
            // (A custom format rounds a tie away from zero, where the standard ones round it to even)
            let mut text = fixed(n.abs(), decimals, false);
            if decimals > required {
                let point = text.find('.').unwrap_or(text.len());
                while text.len() > point + 1 + required && text.ends_with('0') {
                    text.pop();
                }
                if text.ends_with('.') {
                    text.pop();
                }
            }
            // (Each 0 before the point is a digit always written: 00.0 writes 3.1 as 03.1)
            let whole_zeros = spec.split('.').next().unwrap_or_default().chars().filter(|c| *c == '0').count();
            let whole = text.split('.').next().unwrap_or_default().len();
            let text = format!("{}{text}", "0".repeat(whole_zeros.saturating_sub(whole)));
            // (With no 0 before the point a whole part of 0 isn't written: #.## writes 0.5 as .5)
            let text = if whole_zeros == 0 && (text.starts_with("0.") || text == "0") { text[1..].to_string() } else { text };
            let text = if spec.contains(',') { thousands(&text) } else { text };
            if n < 0.0 && text.chars().any(|c| c.is_ascii_digit() && c != '0') { format!("-{text}") } else { text }
        }
        // (A custom format with no digit in it is written as it is, as .NET writes `{` for 5)
        _ if crate::value::powershell_text() && !spec.contains(['0', '#']) => spec.to_string(),
        _ => float_text(n),
    })
}

/// A number's exact decimal digits (as written to every digit it has) and how many of them are before the point.
fn exact_digits(n: f64) -> (Vec<u8>, usize) {
    let text = format!("{:.1100}", n.abs());
    let (int, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let digits = int.bytes().chain(fraction.bytes()).map(|b| b - b'0').collect();
    (digits, int.len())
}

/// The first `keep` digits of a number's exact digits rounded as .NET rounds a number it formats: a tie to even
/// with `even` (its standard formats, F, N, P, E and C), else away from zero (its custom ones, 0.0); true when
/// rounding up made one more digit (9.99 to 10.0).
fn round_digits(digits: &[u8], keep: usize, even: bool) -> (Vec<u8>, bool) {
    let mut kept: Vec<u8> = digits.iter().copied().take(keep).collect();
    kept.resize(keep, 0);
    // (A tie the number really is, a 5 and nothing after: to even with `even`, else up)
    let tie = digits.get(keep) == Some(&5) && digits.iter().skip(keep + 1).all(|d| *d == 0);
    let up = match digits.get(keep) {
        Some(_) if tie && even => kept.last().is_some_and(|d| d % 2 == 1),
        Some(d) => *d >= 5,
        None => false,
    };
    if up {
        for d in kept.iter_mut().rev() {
            if *d == 9 {
                *d = 0;
            } else {
                *d += 1;
                return (kept, false);
            }
        }
        kept.insert(0, 1);
        return (kept, true);
    }
    (kept, false)
}

/// A number with `decimals` digits after the point, rounded as .NET's F format rounds it (`even`) or a custom format.
fn fixed(n: f64, decimals: usize, even: bool) -> String {
    if !n.is_finite() {
        return float_text(n);
    }
    let (digits, point) = exact_digits(n);
    let (kept, grew) = round_digits(&digits, point + decimals, even);
    let point = point + usize::from(grew);
    let text: String = kept.iter().map(|d| char::from(b'0' + d)).collect();
    let (int, fraction) = text.split_at(point);
    let int = int.trim_start_matches('0');
    let int = if int.is_empty() { "0" } else { int };
    let sign = if n.is_sign_negative() { "-" } else { "" };
    if decimals == 0 { format!("{sign}{int}") } else { format!("{sign}{int}.{fraction}") }
}

/// A number as .NET's E format writes it: one digit, the point, `digits` more, then E, a sign and three digits.
fn exponent(n: f64, digits: usize, kind: char) -> String {
    if !n.is_finite() {
        return float_text(n);
    }
    let (all, point) = exact_digits(n);
    let first = all.iter().position(|d| *d != 0);
    let (mantissa, power) = match first {
        None => (vec![0; digits + 1], 0),
        Some(at) => {
            let (kept, grew) = round_digits(&all[at..], digits + 1, true);
            let power = point as i64 - at as i64 - 1 + i64::from(grew);
            (kept[..digits + 1].to_vec(), power)
        }
    };
    let text: String = mantissa.iter().map(|d| char::from(b'0' + d)).collect();
    let (one, rest) = text.split_at(1);
    let sign = if n.is_sign_negative() { "-" } else { "" };
    let point = if rest.is_empty() { String::new() } else { format!(".{rest}") };
    let e = if kind == 'e' { 'e' } else { 'E' };
    format!("{sign}{one}{point}{e}{}{:03}", if power < 0 { '-' } else { '+' }, power.abs())
}

/// A length of time by a .NET custom format: `hh\:mm\:ss`, `mm\:ss`, `%s`, `d\.hh` and the like.
fn span_format(secs: f64, spec: &str) -> String {
    let total = secs.abs();
    let parts = [
        ('d', (total / 86_400.0).trunc() as i64),
        ('h', (total / 3600.0).trunc() as i64 % 24),
        ('m', (total / 60.0).trunc() as i64 % 60),
        ('s', total.trunc() as i64 % 60),
    ];
    let chars: Vec<char> = spec.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            if let Some(next) = chars.get(i + 1) {
                out.push(*next);
            }
            i += 2;
            continue;
        }
        if c == '\'' {
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        let run = chars[i..].iter().take_while(|&&x| x == c).count();
        match parts.iter().find(|(k, _)| *k == c) {
            Some((_, n)) => out.push_str(&format!("{n:0run$}")),
            None if c == 'f' || c == 'F' => {
                let fraction = format!("{:07}", ((total.fract()) * 10_000_000.0).round() as i64);
                out.push_str(&fraction[..run.min(7)]);
            }
            None if c == '%' => {}
            None => (0..run).for_each(|_| out.push(c)),
        }
        i += run;
    }
    out
}

fn thousands(number: &str) -> String {
    let (sign, rest) = number.strip_prefix('-').map(|r| ("-", r)).unwrap_or(("", number));
    let (whole, fraction) = rest.split_once('.').map(|(w, f)| (w, Some(f))).unwrap_or((rest, None));
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    match fraction {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    }
}

pub fn lines(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let (_, subjects) = split_subjects("lines", call.input, call.args, 0)?;
    for subject in subjects {
        for line in subject.to_text().lines() {
            shell.emit(out, Value::Str(line.to_string()));
        }
    }
    Ok(())
}

pub fn split(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("split", call.args, &call.bare, &["r|regex", "n|count="])?;
    let count = args.number("split", "count")?.filter(|n| *n > 0).map(|n| n as usize);
    let (params, subjects) = split_subjects("split", call.input, args.take_rest(), 1)?;
    let separator = params.first().map(Value::to_text);
    for subject in subjects {
        let text = subject.to_text();
        let parts: Vec<String> = match &separator {
            None => text.split_whitespace().map(String::from).collect(),
            Some(sep) if args.has("regex") => {
                // (Groups the pattern captures are parts too, as PowerShell's -split gives them; with a count, at most
                // that many parts, the last the rest)
                let regex = super::regex(sep).map_err(|e| if crate::value::powershell_text() { Flow::Error(e) } else { Flow::Fail(format!("split: {e}")) })?;
                let mut parts = Vec::new();
                let mut start = 0;
                for captures in regex.captures_iter(&text) {
                    let captures = captures.map_err(|e| Flow::Fail(format!("split: {e}")))?;
                    if count.is_some_and(|n| parts.len() + 1 >= n) {
                        break;
                    }
                    let whole = captures.get(0).expect("a match has its whole");
                    if whole.as_str().is_empty() && (whole.start() == 0 || whole.start() == text.len()) {
                        continue;
                    }
                    parts.push(text[start..whole.start()].to_string());
                    for group in captures.iter().skip(1).flatten() {
                        parts.push(group.as_str().to_string());
                    }
                    start = whole.end();
                }
                parts.push(text[start..].to_string());
                parts
            }
            Some(sep) if sep.is_empty() => text.chars().map(String::from).collect(),
            Some(sep) => match count {
                Some(n) => text.splitn(n, sep.as_str()).map(String::from).collect(),
                None => text.split(sep.as_str()).map(String::from).collect(),
            },
        };
        for part in parts {
            shell.emit(out, Value::Str(part));
        }
    }
    Ok(())
}

pub fn join(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = call.args.into_iter();
    let separator = args.next().map(|v| v.to_text()).unwrap_or_default();
    let items: Vec<Value> = match call.input {
        Some(items) => items,
        None => args.flat_map(Value::into_items).collect(),
    };
    let text = items.iter().map(Value::to_text).collect::<Vec<_>>().join(&separator);
    shell.emit(out, Value::Str(text));
    Ok(())
}

/// `out-string [--stream] [--no-newline] [--width n] [values]`: the values (or the input) as the text they're shown as, each line ending with a
/// line end, in one text (each line on its own with --stream), as PowerShell's Out-String gives it: a translated
/// script's objects as its tables and lists, without colors.
pub fn out_string(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("out-string", call.args, &call.bare, &["stream", "no-newline", "width="])?;
    let width = args.number("out-string", "width")?;
    let items: Vec<Value> = match call.input {
        Some(items) => items,
        None => args.rest.clone(),
    };
    let mut lines = Vec::new();
    if crate::value::powershell_text() {
        let mut formatting = crate::ps_format::Formatting::default();
        formatting.plain = true;
        formatting.windows = shell.system.os() == "windows";
        // (A row is cut at the whole width, where a screen keeps its last column free)
        formatting.width = width.map_or_else(|| shell.screen_width(), |w| w.max(1) as usize) + 1;
        formatting.unwrapped = true;
        for item in &items {
            lines.extend(formatting.lines(item));
        }
        if formatting.pending_blank {
            lines.push(String::new());
        }
    } else {
        for item in &items {
            item.display_lines(&mut lines);
        }
    }
    if args.has("stream") {
        for line in lines {
            shell.emit(out, Value::Str(line));
        }
    } else {
        let end = if args.has("no-newline") { "" } else { "\n" };
        shell.emit(out, Value::Str(lines.into_iter().map(|line| line + end).collect()));
    }
    Ok(())
}

/// `format-table [--list] [--property names] [--hide-headers] [values]`: the values (or the input) laid out as
/// PowerShell's Format-Table lays them out when shown (as Format-List's with --list): one value the formatter shows
/// as the table (or list) of them all.
pub fn format_table(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("format-table", call.args, &call.bare, &["list", "property=", "hide-headers"])?;
    let items: Vec<Value> = match call.input {
        Some(items) => items,
        None => args.rest.clone(),
    };
    let items: Vec<Value> = items.into_iter().flat_map(Value::into_items).filter(|v| !matches!(v, Value::Null)).collect();
    let mut map = crate::value::Map::new();
    map.insert("PSView", Value::from(if args.has("list") { "format-list" } else { "format-table" }));
    map.insert("Items", Value::list(items));
    map.insert("Property", args.value("property").cloned().unwrap_or(Value::Null));
    map.insert("HideTableHeaders", Value::Bool(args.has("hide-headers")));
    shell.emit(out, Value::map(map));
    Ok(())
}

fn each_text(shell: &mut Shell, name: &str, call: Call, out: &mut Out, params: usize, f: impl Fn(&[Value], &str) -> Res<Value>) -> Res<()> {
    let (params_given, subjects) = split_subjects(name, call.input, call.args, params)?;
    for subject in subjects {
        let result = f(&params_given, &subject.to_text())?;
        shell.emit(out, result);
    }
    Ok(())
}

fn trim_with(params: &[Value], text: &str, start: bool, end: bool) -> Value {
    let chars: Option<Vec<char>> = params.first().map(|v| v.to_text().chars().collect());
    let matcher = |c: char| match &chars {
        Some(set) => set.contains(&c),
        None => c.is_whitespace(),
    };
    let mut trimmed = text;
    if start {
        trimmed = trimmed.trim_start_matches(matcher);
    }
    if end {
        trimmed = trimmed.trim_end_matches(matcher);
    }
    Value::Str(trimmed.to_string())
}

/// Whether the text command was given a parameter beside its text (`trim "x" text`): with input, any argument is.
fn optional_params(call: &Call) -> usize {
    if call.input.is_some() { 0 } else { call.args.len().saturating_sub(1) }
}

pub fn trim(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let n = optional_params(&call);
    each_text(shell, "trim", call, out, n, |p, t| Ok(trim_with(p, t, true, true)))
}

pub fn trim_start(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let n = optional_params(&call);
    each_text(shell, "trim-start", call, out, n, |p, t| Ok(trim_with(p, t, true, false)))
}

pub fn trim_end(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let n = optional_params(&call);
    each_text(shell, "trim-end", call, out, n, |p, t| Ok(trim_with(p, t, false, true)))
}

pub fn upper(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    each_text(shell, "upper", call, out, 0, |_, t| Ok(Value::Str(t.to_uppercase())))
}

pub fn lower(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    each_text(shell, "lower", call, out, 0, |_, t| Ok(Value::Str(t.to_lowercase())))
}

pub fn replace(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("replace", call.args, &call.bare, &["r|regex", "i|ignore-case", "t|text", "n|count="])?;
    let count = args.number("replace", "count")?.map(|n| n.max(0) as usize);
    let (params, subjects) = split_subjects("replace", call.input, args.take_rest(), 2)?;
    if params.len() < 2 {
        return failed("replace", "needs what to replace and what with");
    }
    let (from, to) = (params[0].to_text(), params[1].to_text());
    let pattern = match (args.has("regex"), args.has("ignore-case")) {
        (true, true) => Some(format!("(?i){from}")),
        (true, false) => Some(from.clone()),
        (false, true) => Some(format!("(?i){}", crate::regex::escape(&from))),
        (false, false) => None,
    };
    for subject in subjects {
        let text = subject.to_text();
        let replaced = match &pattern {
            Some(pattern) => {
                // (A translated script's -replace with a pattern .NET can't read fails as PowerShell's does)
                let regex = super::regex_as(&from, pattern).map_err(|e| match crate::value::powershell_text() {
                    true => Flow::Error(format!("The regular expression pattern {from} is not valid.")),
                    false => Flow::Fail(format!("replace: {e}")),
                })?;
                let to = if args.has("regex") && !args.has("text") { to.clone() } else { to.replace('$', "$$") };
                match count {
                    Some(n) => regex.replacen(&text, n, &to).map_err(|e| Flow::Fail(format!("replace: {e}")))?,
                    None => regex.replace_all(&text, &to).map_err(|e| Flow::Fail(format!("replace: {e}")))?,
                }
            }
            None if from.is_empty() => text,
            None => match count {
                Some(n) => text.replacen(&from, &to, n),
                None => text.replace(&from, &to),
            },
        };
        shell.emit(out, Value::Str(replaced));
    }
    Ok(())
}

pub fn substr(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let n = if call.input.is_some() { 0 } else { call.args.len().saturating_sub(1).max(1) };
    each_text(shell, "substr", call, out, n, |p, t| {
        let Some(start) = p.first().and_then(Value::as_int) else { return failed("substr", "needs where to start") };
        let chars: Vec<char> = t.chars().collect();
        let start = (start.max(0) as usize).min(chars.len());
        let end = match p.get(1).and_then(Value::as_int) {
            Some(len) => (start + len.max(0) as usize).min(chars.len()),
            None => chars.len(),
        };
        Ok(Value::Str(chars[start..end].iter().collect()))
    })
}

pub fn len(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let value = match (call.input, call.args.into_iter().next()) {
        (_, Some(value)) => value,
        (Some(items), None) => collapse(items),
        (None, None) => return failed("len", "needs a value"),
    };
    let n = match &value {
        Value::Str(s) => s.chars().count(),
        Value::List(items) => items.borrow().len(),
        Value::Map(map) => map.borrow().0.len(),
        Value::Null => 0,
        other => other.to_text().chars().count(),
    };
    shell.emit(out, Value::Int(n as i64));
    Ok(())
}

pub fn contains(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("contains", call.args, &call.bare, &["i|ignore-case"])?;
    let mut rest = args.take_rest().into_iter();
    let Some(needle) = rest.next() else { return failed("contains", "needs what to look for") };
    let haystack = match (rest.next(), call.input) {
        (Some(value), _) => value,
        (None, Some(items)) => collapse(items),
        (None, None) => return failed("contains", "needs where to look"),
    };
    let fold = |s: String| if args.has("ignore-case") { s.to_lowercase() } else { s };
    let found = match &haystack {
        Value::List(items) => items.borrow().iter().any(|item| {
            if args.has("ignore-case") { fold(item.to_text()) == fold(needle.to_text()) } else { crate::value::equals_as_operator(item, &needle) }
        }),
        Value::Map(map) => map.borrow().get(&needle.to_text()).is_some(),
        other => fold(other.to_text()).contains(&fold(needle.to_text())),
    };
    shell.emit(out, Value::Bool(found));
    Ok(())
}

fn affix(shell: &mut Shell, name: &str, call: Call, out: &mut Out, start: bool) -> Res<()> {
    let mut args = Args::parse(name, call.args, &call.bare, &["i|ignore-case"])?;
    let (params, subjects) = split_subjects(name, call.input, args.take_rest(), 1)?;
    let Some(part) = params.first().map(Value::to_text) else { return failed(name, "needs the text to look for") };
    let fold = |s: &str| if args.has("ignore-case") { s.to_lowercase() } else { s.to_string() };
    for subject in subjects {
        let text = fold(&subject.to_text());
        let found = if start { text.starts_with(&fold(&part)) } else { text.ends_with(&fold(&part)) };
        shell.emit(out, Value::Bool(found));
    }
    Ok(())
}

pub fn starts_with(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    affix(shell, "starts-with", call, out, true)
}

pub fn ends_with(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    affix(shell, "ends-with", call, out, false)
}

/// `index-of [--last] [--from n] value [text | list]`: where in text the value first (or last) is, in characters,
/// or which item of a list it is; -1 when it isn't.
pub fn index_of(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("index-of", call.args, &call.bare, &["last", "from="])?;
    let from = args.number("index-of", "from")?.unwrap_or(0).max(0) as usize;
    let mut rest = args.take_rest();
    if rest.is_empty() {
        return failed("index-of", "needs what to look for");
    }
    let needle = rest.remove(0);
    if let Some(Value::List(items)) = rest.first() {
        let found = items.borrow().iter().position(|i| crate::value::equals_as_operator(i, &needle));
        shell.emit(out, Value::Int(found.map(|i| i as i64).unwrap_or(-1)));
        return Ok(());
    }
    let (_, subjects) = split_subjects("index-of", call.input, rest, 0)?;
    let part = needle.to_text();
    for subject in subjects {
        let text = subject.to_text();
        let start = text.char_indices().nth(from).map(|(b, _)| b).unwrap_or(text.len());
        let found = if args.has("last") { text.rfind(&part) } else { text[start..].find(&part).map(|at| at + start) };
        shell.emit(out, Value::Int(found.map(|at| text[..at].chars().count() as i64).unwrap_or(-1)));
    }
    Ok(())
}

/// `chars [text]`: text's characters, each as text of its own, as [char[]] and .ToCharArray() give.
pub fn chars(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in super::subjects(call.input, call.args) {
        let list = value.to_text().chars().map(|c| Value::Str(c.to_string())).collect();
        shell.emit(out, Value::list(list));
    }
    Ok(())
}

/// `char number`: the character a number is (as [char]65 is A), or text's first character.
pub fn char_(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    // (--code: a character's number, as [int][char]'A' is 65)
    if call.args.first().is_some_and(|a| matches!(a, Value::Str(s) if s == "--code")) {
        for value in call.args.iter().skip(1) {
            let n = match value {
                Value::Int(n) => *n,
                other => other.to_text().chars().next().map(|c| i64::from(u32::from(c))).unwrap_or(0),
            };
            shell.emit(out, Value::Int(n));
        }
        return Ok(());
    }
    for value in super::subjects(call.input, call.args) {
        let c = match &value {
            Value::Int(n) => u32::try_from(*n).ok().and_then(char::from_u32),
            Value::Str(s) if s.chars().count() == 1 => s.chars().next(),
            // (Text of more or less than one character isn't one, as PowerShell's [char] refuses it)
            Value::Str(_) if crate::value::powershell_text() => {
                return super::failed_cast("char", &value, "System.Char", "String must be exactly one character long.", "");
            }
            other => match other.as_int() {
                Some(n) => u32::try_from(n).ok().and_then(char::from_u32),
                None => other.to_text().chars().next(),
            },
        };
        match c {
            Some(c) => shell.emit(out, Value::Str(c.to_string())),
            None => return failed("char", format!("'{}' isn't a character", value.to_text())),
        }
    }
    Ok(())
}

pub fn like(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("like", call.args, &call.bare, &["c|case-sensitive", "of=", "not"])?;
    // (--of: the value tested whole, as PowerShell's -like and -notlike take their left side: a list in a translated
    // script is filtered, its items that match (or don't, with --not) given as a list; else whether it matches)
    if let Some(of) = args.value("of").cloned() {
        let Some(pattern) = args.take_rest().first().map(Value::to_text) else { return failed("like", "needs a pattern") };
        let test = |value: &Value| crate::glob::matches(&pattern, &value.to_text(), !args.has("case-sensitive")) != args.has("not");
        let result = match &of {
            Value::List(items) if crate::value::powershell_text() => Value::list(items.borrow().iter().filter(|item| test(item)).cloned().collect()),
            other => Value::Bool(test(other)),
        };
        shell.emit(out, result);
        return Ok(());
    }
    let (params, subjects) = split_subjects("like", call.input, args.take_rest(), 1)?;
    let Some(pattern) = params.first().map(Value::to_text) else { return failed("like", "needs a pattern") };
    for subject in subjects {
        let found = crate::glob::matches(&pattern, &subject.to_text(), !args.has("case-sensitive"));
        shell.emit(out, Value::Bool(found));
    }
    Ok(())
}

pub fn html_encode(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    if call.args.first().is_some_and(|a| matches!(a, Value::Str(s) if s == "-d")) && call.bare.first() == Some(&true) {
        let call = Call { name: call.name, args: call.args[1..].to_vec(), bare: call.bare[1..].to_vec(), input: call.input };
        return each_text(shell, "html-encode", call, out, 0, |_, t| {
            let mut text = t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'");
            text = text.replace("&nbsp;", "\u{a0}");
            Ok(Value::Str(text.replace("&amp;", "&")))
        });
    }
    each_text(shell, "html-encode", call, out, 0, |_, t| {
        let mut encoded = String::new();
        for c in t.chars() {
            match c {
                '&' => encoded.push_str("&amp;"),
                '<' => encoded.push_str("&lt;"),
                '>' => encoded.push_str("&gt;"),
                '"' => encoded.push_str("&quot;"),
                '\'' => encoded.push_str("&#39;"),
                c => encoded.push(c),
            }
        }
        Ok(Value::Str(encoded))
    })
}

pub fn regex_escape(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    each_text(shell, "regex-escape", call, out, 0, |_, t| Ok(Value::Str(crate::regex::escape(t))))
}

pub fn from_json(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let text = match (call.args.into_iter().next(), call.input) {
        (Some(value), _) => value.to_text(),
        (None, Some(items)) => items.iter().map(Value::to_text).collect::<Vec<_>>().join("\n"),
        (None, None) => return failed("from-json", "needs JSON text"),
    };
    let value = crate::json::read(&text).map_err(|e| Flow::Fail(format!("from-json: {e}")))?;
    shell.emit(out, value);
    Ok(())
}

pub fn to_json(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("to-json", call.args, &call.bare, &["compress", "depth="])?;
    // (A translated script's ConvertTo-Json goes 2 levels in unless told otherwise, as PowerShell's does)
    let depth = match args.number("to-json", "depth")? {
        Some(n) => Some(usize::try_from(n).map_err(|_| Flow::Fail(format!("to-json: --depth {n} is less than 0")))?),
        None if crate::value::powershell_text() => Some(2),
        None => None,
    };
    let value = match (args.take_rest().into_iter().next(), call.input) {
        (Some(value), _) => value,
        (None, Some(items)) => collapse(items),
        (None, None) => return failed("to-json", "needs a value"),
    };
    let (json, cut) = crate::json::write_to_depth(&value, !args.has("compress"), depth);
    if cut {
        let depth = depth.unwrap_or_default();
        shell.write_out(&format!("{}\n", warning_text(shell, &format!("Resulting JSON is truncated as serialization has exceeded the set depth of {depth}."))));
    }
    shell.emit(out, Value::Str(json));
    Ok(())
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
