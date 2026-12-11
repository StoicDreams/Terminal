//! PowerShell's CLIXML, as Export-Clixml and ConvertTo-CliXml write values and Import-Clixml reads them back: text,
//! numbers, true and false, dates, lengths of time, versions, lists, hashtables and objects.

use crate::value::{Map, MapKind, Value};

/// An XML element as CLIXML holds one: its name, attributes, text and children.
#[derive(Debug, Default)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<Element>,
    /// The element's text in pieces, each with how many child elements come before it, to keep their order
    pub texts: Vec<(usize, String)>,
}

impl Element {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }
}

/// XML's entities read back (`&lt;`, `&#65;` ...).
pub fn xml_unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        let Some(end) = after.find(';') else {
            out.push_str(after);
            return out;
        };
        let entity = &after[1..end];
        let c = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") => u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32),
            _ if entity.starts_with('#') => entity[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => out.push(c),
            None => out.push_str(&after[..=end]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Text with XML's special characters as entities.
pub fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// How deep XML's elements may nest: deeper ones are refused, as everything reading the elements after (their text,
/// a path through them, their values) goes down them one level at a time.
pub const MAX_DEPTH: usize = 256;

/// XML read into its elements: the document's root, or why it can't be.
pub fn parse_xml(text: &str) -> Result<Element, String> {
    let mut stack: Vec<Element> = vec![Element::default()];
    let mut rest = text.trim_start_matches('\u{feff}');
    while !rest.is_empty() {
        let Some(at) = rest.find('<') else {
            stack.last_mut().expect("root").text.push_str(&xml_unescape(rest));
            break;
        };
        if at > 0 {
            let piece = xml_unescape(&rest[..at]);
            let top = stack.last_mut().expect("root");
            top.text.push_str(&piece);
            top.texts.push((top.children.len(), piece));
        }
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix("<?") {
            rest = after.split_once("?>").map(|(_, r)| r).ok_or("an instruction isn't closed")?;
            continue;
        }
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.split_once("-->").map(|(_, r)| r).ok_or("a comment isn't closed")?;
            continue;
        }
        if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let (data, r) = after.split_once("]]>").ok_or("a CDATA section isn't closed")?;
            let top = stack.last_mut().expect("root");
            top.text.push_str(data);
            top.texts.push((top.children.len(), data.to_string()));
            rest = r;
            continue;
        }
        if let Some(after) = rest.strip_prefix("<!") {
            rest = after.split_once('>').map(|(_, r)| r).ok_or("a declaration isn't closed")?;
            continue;
        }
        let end = rest.find('>').ok_or("a tag isn't closed")?;
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            let done = stack.pop().ok_or("a closing tag has no opening one")?;
            if done.name != name.trim() || stack.is_empty() {
                return Err(format!("</{}> closes <{}>", name.trim(), done.name));
            }
            stack.last_mut().expect("parent").children.push(done);
            continue;
        }
        let closed = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let (name, mut attrs) = tag.split_once(char::is_whitespace).map(|(n, a)| (n, a.trim())).unwrap_or((tag, ""));
        let mut element = Element { name: name.to_string(), ..Default::default() };
        while let Some(eq) = attrs.find('=') {
            let key = attrs[..eq].trim().to_string();
            let after = attrs[eq + 1..].trim_start();
            let quote = after.chars().next().ok_or("an attribute has no value")?;
            if quote != '"' && quote != '\'' {
                return Err("an attribute's value isn't in quotes".into());
            }
            let close = after[1..].find(quote).ok_or("an attribute's value isn't closed")?;
            element.attributes.push((key, xml_unescape(&after[1..=close])));
            attrs = after[close + 2..].trim_start();
        }
        if closed {
            stack.last_mut().expect("parent").children.push(element);
        } else {
            if stack.len() > MAX_DEPTH {
                return Err(format!("its elements nest deeper than {MAX_DEPTH}"));
            }
            stack.push(element);
        }
    }
    if stack.len() != 1 {
        return Err(format!("<{}> isn't closed", stack.last().map(|e| e.name.as_str()).unwrap_or("")));
    }
    let mut root = stack.pop().expect("one");
    match root.children.len() {
        1 => Ok(root.children.remove(0)),
        _ => Err("it has no single root element".into()),
    }
}

/// Text as CLIXML keeps it: control characters as `_xHHHH_`, and an underscore that would read as one escaped too.
fn encode_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let looks_escaped = *c == '_' && chars.get(i + 1) == Some(&'x');
        if (*c as u32) < 0x20 || looks_escaped {
            out.push_str(&format!("_x{:04X}_", *c as u32));
        } else {
            out.push_str(&xml_escape(&c.to_string()));
        }
    }
    out
}

/// CLIXML's `_xHHHH_` escapes read back.
fn decode_text(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("_x") {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        match after.get(2..6).and_then(|h| u32::from_str_radix(h, 16).ok()).filter(|_| after.get(6..7) == Some("_")).and_then(char::from_u32) {
            Some(c) => {
                out.push(c);
                rest = &after[7..];
            }
            None => {
                out.push_str("_x");
                rest = &after[2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A length of time as ISO 8601 writes one (`PT1H2M3S`), as CLIXML keeps a TimeSpan.
fn duration_text(secs: f64) -> String {
    let negative = secs < 0.0;
    let total_ms = (secs.abs() * 1000.0).round() as i64;
    let (days, rest) = (total_ms / 86_400_000, total_ms % 86_400_000);
    let (hours, minutes, ms) = (rest / 3_600_000, rest % 3_600_000 / 60_000, rest % 60_000);
    let mut text = String::from(if negative { "-P" } else { "P" });
    if days > 0 {
        text.push_str(&format!("{days}D"));
    }
    if hours > 0 || minutes > 0 || ms > 0 || days == 0 {
        text.push('T');
        if hours > 0 {
            text.push_str(&format!("{hours}H"));
        }
        if minutes > 0 {
            text.push_str(&format!("{minutes}M"));
        }
        if ms > 0 || (days == 0 && hours == 0 && minutes == 0) {
            let s = ms as f64 / 1000.0;
            text.push_str(&format!("{}S", crate::value::float_text(s)));
        }
    }
    text
}

/// An ISO 8601 length of time read back, in seconds.
fn parse_duration(text: &str) -> Option<f64> {
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let text = text.strip_prefix('P')?;
    let (date, time) = text.split_once('T').unwrap_or((text, ""));
    let mut secs = 0.0;
    let mut take = |part: &str, units: &[(char, f64)]| -> Option<()> {
        let mut number = String::new();
        for c in part.chars() {
            match units.iter().find(|(u, _)| *u == c) {
                Some((_, size)) => {
                    secs += number.parse::<f64>().ok()? * size;
                    number.clear();
                }
                None => number.push(c),
            }
        }
        number.is_empty().then_some(())
    };
    take(date, &[('D', 86_400.0)])?;
    take(time, &[('H', 3600.0), ('M', 60.0), ('S', 1.0)])?;
    Some(if negative { -secs } else { secs })
}

/// A double as .NET's round-trip format writes it (`1E+20`, `0.1`).
fn double_text(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let plain = format!("{f}");
    let exponent = if f == 0.0 { 0 } else { f.abs().log10().floor() as i32 };
    if !(-5..15).contains(&exponent) {
        let text = format!("{f:E}");
        let (mantissa, power) = text.split_once('E').unwrap_or((&text, "0"));
        let power: i32 = power.parse().unwrap_or(0);
        return format!("{mantissa}E{}{:02}", if power < 0 { '-' } else { '+' }, power.abs());
    }
    plain
}

/// Writes values as CLIXML, giving each object (and type list) its reference number.
struct Writer {
    text: String,
    objects: usize,
    types: Vec<&'static str>,
    /// The lists and maps written so far, with their reference numbers: one met again (held twice, or holding
    /// itself) is written as a `<Ref>` to it, as PowerShell's serializer writes it
    written: Vec<(*const (), usize)>,
}

impl Writer {
    fn type_names(&mut self, kind: &'static str, names: &[&str], pad: &str) {
        match self.types.iter().position(|t| *t == kind) {
            Some(at) => self.text.push_str(&format!("{pad}  <TNRef RefId=\"{at}\" />\n")),
            None => {
                let at = self.types.len();
                self.types.push(kind);
                self.text.push_str(&format!("{pad}  <TN RefId=\"{at}\">\n"));
                for name in names {
                    self.text.push_str(&format!("{pad}    <T>{name}</T>\n"));
                }
                self.text.push_str(&format!("{pad}  </TN>\n"));
            }
        }
    }

    /// A `<Ref>` to a list or map already written, when it was.
    fn reference(&self, at: *const (), pad: &str, n: &str) -> Option<String> {
        let (_, id) = self.written.iter().find(|(p, _)| *p == at)?;
        Some(format!("{pad}<Ref{n} RefId=\"{id}\" />\n"))
    }

    fn value(&mut self, value: &Value, name: Option<&str>, depth: usize) {
        let pad = "  ".repeat(depth);
        let n = name.map(|n| format!(" N=\"{}\"", encode_text(n))).unwrap_or_default();
        let simple = |tag: &str, text: String| format!("{pad}<{tag}{n}>{text}</{tag}>\n");
        let line = match value {
            Value::Null => format!("{pad}<Nil{n} />\n"),
            Value::Bool(b) => simple("B", b.to_string()),
            Value::Int(i) if i32::try_from(*i).is_ok() => simple("I32", i.to_string()),
            Value::Int(i) => simple("I64", i.to_string()),
            Value::Float(f) => simple("Db", double_text(*f)),
            Value::Str(s) => simple("S", encode_text(s)),
            Value::File(f) => simple("S", encode_text(&crate::value::path_text(&f.path))),
            Value::Block(b) => simple("SBK", encode_text(&b.source)),
            Value::Date(d) => {
                let fraction = if d.ms.rem_euclid(1000) != 0 { ".fff" } else { "" };
                simple("DT", d.format(&format!("yyyy-MM-ddTHH:mm:ss{fraction}zzz")))
            }
            Value::Span(secs) => simple("TS", duration_text(*secs)),
            Value::Version(v) => simple("Version", v.iter().map(i64::to_string).collect::<Vec<_>>().join(".")),
            Value::List(items) => {
                if let Some(line) = self.reference(std::rc::Rc::as_ptr(items).cast(), &pad, &n) {
                    self.text.push_str(&line);
                    return;
                }
                let id = self.objects;
                self.written.push((std::rc::Rc::as_ptr(items).cast(), id));
                self.objects += 1;
                self.text.push_str(&format!("{pad}<Obj{n} RefId=\"{id}\">\n"));
                self.type_names("list", &["System.Object[]", "System.Array", "System.Object"], &pad);
                self.text.push_str(&format!("{pad}  <LST>\n"));
                for item in items.borrow().iter() {
                    self.value(item, None, depth + 2);
                }
                self.text.push_str(&format!("{pad}  </LST>\n{pad}</Obj>\n"));
                return;
            }
            Value::Map(map) => {
                // (A map standing for a .NET value that writes itself as text is that text)
                if let Some(Value::Str(text)) = map.borrow().get("ToString") {
                    self.text.push_str(&simple("S", encode_text(text)));
                    return;
                }
                if let Some(line) = self.reference(std::rc::Rc::as_ptr(map).cast(), &pad, &n) {
                    self.text.push_str(&line);
                    return;
                }
                let id = self.objects;
                self.written.push((std::rc::Rc::as_ptr(map).cast(), id));
                self.objects += 1;
                self.text.push_str(&format!("{pad}<Obj{n} RefId=\"{id}\">\n"));
                if map.borrow().1 == MapKind::Ordered {
                    self.type_names("ordered", &["System.Collections.Specialized.OrderedDictionary", "System.Object"], &pad);
                }
                if map.borrow().1.is_table() {
                    if map.borrow().1 != MapKind::Ordered {
                        self.type_names("table", &["System.Collections.Hashtable", "System.Object"], &pad);
                    }
                    self.text.push_str(&format!("{pad}  <DCT>\n"));
                    for (key, item) in &map.borrow().0 {
                        self.text.push_str(&format!("{pad}    <En>\n"));
                        self.value(&Value::Str(key.clone()), Some("Key"), depth + 3);
                        self.value(item, Some("Value"), depth + 3);
                        self.text.push_str(&format!("{pad}    </En>\n"));
                    }
                    self.text.push_str(&format!("{pad}  </DCT>\n"));
                } else {
                    self.type_names("object", &["System.Management.Automation.PSCustomObject", "System.Object"], &pad);
                    self.text.push_str(&format!("{pad}  <MS>\n"));
                    for (key, item) in map.borrow().0.iter().filter(|(k, _)| !crate::ps_format::VIEW_KEYS.contains(&k.as_str())) {
                        self.value(item, Some(key), depth + 2);
                    }
                    self.text.push_str(&format!("{pad}  </MS>\n"));
                }
                self.text.push_str(&format!("{pad}</Obj>\n"));
                return;
            }
        };
        self.text.push_str(&line);
    }
}

/// Values as one CLIXML document, as ConvertTo-CliXml writes them (with no line end after it).
pub fn write(values: &[Value]) -> String {
    let mut writer = Writer { text: String::from("<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n"), objects: 0, types: Vec::new(), written: Vec::new() };
    for value in values {
        writer.value(value, None, 1);
    }
    writer.text.push_str("</Objs>");
    writer.text
}

/// The values a CLIXML document holds.
/// (`offset` gives the local time's offset from UTC, in minutes, at a moment, for dates read back as local)
pub fn read(text: &str, offset: &dyn Fn(i64) -> i32) -> Result<Vec<Value>, String> {
    let root = parse_xml(text)?;
    if root.name != "Objs" {
        return Err(format!("its root is <{}>, not <Objs>", root.name));
    }
    let mut refs = Refs { kept: Vec::new(), copies_left: MAX_COPIED };
    root.children.iter().map(|e| value_of(e, &mut refs, offset)).collect()
}

/// How many values the `<Ref>`s of one document may copy in all: each copies the whole object it names, so objects
/// referring to ones referring to others (as an XML entity bomb does) would otherwise make far more than is written.
const MAX_COPIED: usize = 1_000_000;

/// The objects read so far by their RefId, each with how many values it holds, and how many more may be copied.
struct Refs {
    kept: Vec<(String, Value, usize)>,
    copies_left: usize,
}

/// How many values a value is made of.
fn value_count(value: &Value) -> usize {
    // (A list or map holding itself counts once)
    let Some(_walking) = crate::value::walk_into("count", value) else { return 1 };
    match value {
        Value::List(items) => 1 + items.borrow().iter().map(value_count).sum::<usize>(),
        Value::Map(map) => 1 + map.borrow().0.iter().map(|(_, v)| value_count(v)).sum::<usize>(),
        _ => 1,
    }
}

fn value_of(element: &Element, refs: &mut Refs, offset: &dyn Fn(i64) -> i32) -> Result<Value, String> {
    let text = || decode_text(&element.text);
    let number = |kind: &str| -> Result<Value, String> {
        let t = element.text.trim();
        t.parse::<i64>().map(Value::Int).or_else(|_| t.parse::<f64>().map(Value::Float)).map_err(|_| format!("<{kind}> holds '{t}', not a number"))
    };
    Ok(match element.name.as_str() {
        "Nil" => Value::Null,
        "B" => Value::Bool(element.text.trim() == "true"),
        "I32" | "I64" | "I16" | "U16" | "U32" | "U64" | "By" | "SB" => number(&element.name)?,
        "C" => element.text.trim().parse::<u32>().ok().and_then(char::from_u32).map(|c| Value::Str(c.to_string())).unwrap_or(Value::Null),
        "Db" | "Sg" | "D" => match element.text.trim() {
            "Infinity" => Value::Float(f64::INFINITY),
            "-Infinity" => Value::Float(f64::NEG_INFINITY),
            "NaN" => Value::Float(f64::NAN),
            t => Value::Float(t.parse().map_err(|_| format!("<{}> holds '{t}', not a number", element.name))?),
        },
        "S" | "URI" | "G" | "XD" | "SBK" => Value::Str(text()),
        "DT" => crate::clock::parse(element.text.trim(), offset).map(|d| Value::Date(crate::clock::Date { ms: d.ms, offset: offset(d.ms.div_euclid(1000)) })).unwrap_or_else(|| Value::Str(text())),
        "TS" => parse_duration(element.text.trim()).map(Value::Span).unwrap_or_else(|| Value::Str(text())),
        "Version" => crate::value::parse_version(element.text.trim()).map(Value::Version).unwrap_or_else(|| Value::Str(text())),
        "Ref" => {
            let id = element.attribute("RefId").unwrap_or_default();
            let (_, value, count) = refs.kept.iter().find(|(r, _, _)| r == id).ok_or_else(|| format!("no object {id} for a <Ref>"))?;
            refs.copies_left = refs.copies_left.checked_sub(*count).ok_or_else(|| format!("its <Ref>s copy more than {MAX_COPIED} values"))?;
            value.clone()
        }
        "Obj" => {
            let value = if let Some(list) = ["LST", "IE", "STK", "QUE"].iter().find_map(|n| element.child(n)) {
                Value::list(list.children.iter().map(|c| value_of(c, refs, offset)).collect::<Result<_, _>>()?)
            } else if let Some(dict) = element.child("DCT") {
                let mut map = Map::table();
                for entry in dict.children.iter().filter(|c| c.name == "En") {
                    let key = entry.children.iter().find(|c| c.attribute("N") == Some("Key")).map(|k| value_of(k, refs, offset)).transpose()?.unwrap_or(Value::Null);
                    let item = entry.children.iter().find(|c| c.attribute("N") == Some("Value")).map(|v| value_of(v, refs, offset)).transpose()?.unwrap_or(Value::Null);
                    map.insert(key.to_text(), item);
                }
                Value::map(map)
            } else if let Some(members) = element.child("MS").or_else(|| element.child("Props")) {
                let mut map = Map::new();
                for member in &members.children {
                    let name = member.attribute("N").map(decode_text).unwrap_or_default();
                    map.insert(name, value_of(member, refs, offset)?);
                }
                Value::map(map)
            } else if let Some(text) = element.child("ToString") {
                Value::Str(decode_text(&text.text))
            } else {
                Value::Null
            };
            if let Some(id) = element.attribute("RefId") {
                refs.kept.push((id.to_string(), value.clone(), value_count(&value)));
            }
            value
        }
        other => return Err(format!("it holds <{other}>, which it can't read")),
    })
}

#[cfg(test)]
#[path = "clixml_tests.rs"]
mod tests;
