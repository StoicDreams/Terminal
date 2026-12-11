//! JSON read into values and written from them, for `from-json` and `to-json`.

use crate::value::{Map, Value, float_text, path_text};

/// Reads JSON text into a value.
pub fn read(text: &str) -> Result<Value, String> {
    let mut reader = Reader { chars: text.chars().collect(), at: 0, depth: 0 };
    reader.space();
    let value = reader.value()?;
    reader.space();
    if reader.at < reader.chars.len() {
        return Err(format!("JSON has more after its value, at character {}", reader.at + 1));
    }
    Ok(value)
}

/// The deepest lists and objects may nest (as PowerShell's ConvertFrom-Json allows): each is read by recursion.
const MAX_DEPTH: usize = 1024;

struct Reader {
    chars: Vec<char>,
    at: usize,
    depth: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn fail<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("JSON {what} at character {}", self.at + 1))
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.peek() == Some(c) {
            self.at += 1;
            Ok(())
        } else {
            self.fail(&format!("needs '{c}'"))
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        if matches!(self.peek(), Some('{' | '[')) {
            if self.depth == MAX_DEPTH {
                return self.fail(&format!("nests deeper than {MAX_DEPTH}"));
            }
            self.depth += 1;
            let value = self.nested();
            self.depth -= 1;
            return value;
        }
        self.nested()
    }

    fn nested(&mut self) -> Result<Value, String> {
        match self.peek() {
            Some('{') => {
                self.at += 1;
                let mut map = Map::new();
                self.space();
                if self.peek() == Some('}') {
                    self.at += 1;
                    return Ok(Value::Map(map));
                }
                loop {
                    self.space();
                    let key = self.string()?;
                    self.space();
                    self.expect(':')?;
                    self.space();
                    let value = self.value()?;
                    map.insert(key, value);
                    self.space();
                    match self.peek() {
                        Some(',') => self.at += 1,
                        Some('}') => {
                            self.at += 1;
                            return Ok(Value::Map(map));
                        }
                        _ => return self.fail("needs ',' or '}'"),
                    }
                }
            }
            Some('[') => {
                self.at += 1;
                let mut items = Vec::new();
                self.space();
                if self.peek() == Some(']') {
                    self.at += 1;
                    return Ok(Value::List(items));
                }
                loop {
                    self.space();
                    items.push(self.value()?);
                    self.space();
                    match self.peek() {
                        Some(',') => self.at += 1,
                        Some(']') => {
                            self.at += 1;
                            return Ok(Value::List(items));
                        }
                        _ => return self.fail("needs ',' or ']'"),
                    }
                }
            }
            Some('"') => self.string().map(Value::Str),
            Some('t') => self.word("true", Value::Bool(true)),
            Some('f') => self.word("false", Value::Bool(false)),
            Some('n') => self.word("null", Value::Null),
            Some(c) if c == '-' || c.is_ascii_digit() => {
                let start = self.at;
                while self.peek().is_some_and(|c| c.is_ascii_digit() || "+-.eE".contains(c)) {
                    self.at += 1;
                }
                let text: String = self.chars[start..self.at].iter().collect();
                match crate::value::parse_number(&text) {
                    Some(n) => Ok(n.value()),
                    None => self.fail("has a number it can't read"),
                }
            }
            _ => self.fail("needs a value"),
        }
    }

    fn word(&mut self, word: &str, value: Value) -> Result<Value, String> {
        let end = self.at + word.len();
        if end <= self.chars.len() && self.chars[self.at..end].iter().copied().eq(word.chars()) {
            self.at = end;
            Ok(value)
        } else {
            self.fail("needs a value")
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect('"')?;
        let mut text = String::new();
        loop {
            let Some(c) = self.peek() else { return self.fail("text has no end") };
            self.at += 1;
            match c {
                '"' => return Ok(text),
                '\\' => {
                    let Some(e) = self.peek() else { return self.fail("text has no end") };
                    self.at += 1;
                    match e {
                        'n' => text.push('\n'),
                        't' => text.push('\t'),
                        'r' => text.push('\r'),
                        'b' => text.push('\u{8}'),
                        'f' => text.push('\u{c}'),
                        'u' => {
                            let code = self.hex4()?;
                            // A pair of surrogates is one character; a high one without its low one is no character,
                            // and what follows it is read as itself
                            let low = self.chars.get(self.at..self.at + 6).filter(|c| c[..2] == ['\\', 'u']).and_then(|c| {
                                let digits: String = c[2..].iter().collect();
                                u32::from_str_radix(&digits, 16).ok().filter(|low| (0xDC00..0xE000).contains(low) && digits.chars().all(|d| d.is_ascii_hexdigit()))
                            });
                            if (0xD800..0xDC00).contains(&code) && let Some(low) = low {
                                self.at += 6;
                                let joined = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                text.push(char::from_u32(joined).unwrap_or('\u{FFFD}'));
                            } else {
                                text.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                            }
                        }
                        other => text.push(other),
                    }
                }
                other => text.push(other),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let end = self.at + 4;
        let digits: String = self.chars.get(self.at..end).map(|c| c.iter().collect()).unwrap_or_default();
        match u32::from_str_radix(&digits, 16) {
            Ok(code) if digits.len() == 4 && digits.chars().all(|d| d.is_ascii_hexdigit()) => {
                self.at = end;
                Ok(code)
            }
            _ => self.fail("has a \\u escape it can't read"),
        }
    }
}

/// A value as JSON, indented by two spaces when `pretty`.
pub fn write(value: &Value, pretty: bool) -> String {
    let mut out = String::new();
    write_into(value, pretty, 0, &mut out);
    out
}

fn write_into(value: &Value, pretty: bool, depth: usize, out: &mut String) {
    let indent = |out: &mut String, depth: usize| {
        if pretty {
            out.push('\n');
            out.push_str(&"  ".repeat(depth));
        }
    };
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(n) => out.push_str(&n.to_string()),
        Value::Float(f) if f.is_finite() => out.push_str(&float_text(*f)),
        Value::Float(_) => out.push_str("null"),
        Value::Str(s) => quote_into(s, out),
        Value::File(f) => quote_into(&path_text(&f.path), out),
        Value::Block(b) => quote_into(&b.source, out),
        Value::Date(d) => quote_into(&d.format("o"), out),
        Value::Span(_) | Value::Version(_) => quote_into(&value.to_text(), out),
        Value::List(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                indent(out, depth + 1);
                write_into(item, pretty, depth + 1, out);
            }
            indent(out, depth);
            out.push(']');
        }
        Value::Map(map) => {
            if map.0.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (key, item)) in map.0.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                indent(out, depth + 1);
                quote_into(key, out);
                out.push_str(if pretty { ": " } else { ":" });
                write_into(item, pretty, depth + 1, out);
            }
            indent(out, depth);
            out.push('}');
        }
    }
}

/// Text as a JSON string.
pub fn quote(text: &str) -> String {
    let mut out = String::new();
    quote_into(text, &mut out);
    out
}

fn quote_into(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_reads_into_values_and_writes_back_the_same() {
        let text = r#"{"name":"app","port":8080,"ratio":0.5,"on":true,"none":null,"tags":["a","b"],"nested":{}}"#;
        let value = read(text).unwrap();
        assert_eq!(value.field("port"), Some(Value::Int(8080)));
        assert_eq!(write(&value, false), text);
    }

    #[test]
    fn pretty_json_is_indented_by_two_spaces() {
        let value = read(r#"{"a":[1,2],"b":"x"}"#).unwrap();
        assert_eq!(write(&value, true), "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": \"x\"\n}");
    }

    #[test]
    fn escapes_are_read_and_written() {
        let value = read(r#""line\n\"q\" é 😀""#).unwrap();
        assert_eq!(value, Value::from("line\n\"q\" é 😀"));
        assert_eq!(quote("a\"b\\c\n\u{1}"), r#""a\"b\\c\n\u0001""#);
    }

    #[test]
    fn broken_json_says_where() {
        assert!(read("{\"a\": }").unwrap_err().contains("character 7"));
        assert!(read("[1, 2").is_err());
        assert!(read("1 2").unwrap_err().contains("more after"));
        for (text, says) in [
            ("{\"a\": 1 \"b\": 2}", "JSON needs ',' or '}' at character 9"),
            ("[1 2]", "JSON needs ',' or ']' at character 4"),
            ("-", "JSON has a number it can't read at character 2"),
            ("fals", "JSON needs a value at character 1"),
            ("nul", "JSON needs a value at character 1"),
            ("?", "JSON needs a value at character 1"),
            ("\"open", "JSON text has no end at character 6"),
            ("\"open\\", "JSON text has no end at character 7"),
            ("{1: 2}", "JSON needs '\"' at character 2"),
            ("{\"a\" 1}", "JSON needs ':' at character 6"),
            ("\"\\u12\"", "JSON has a \\u escape it can't read at character 4"),
            ("\"\\u12", "JSON has a \\u escape it can't read at character 4"),
        ] {
            assert_eq!(read(text).unwrap_err(), says, "{text}");
        }
    }

    #[test]
    fn every_value_and_escape_is_read() {
        let value = read(" [false, true, null, -1.5e2, 7, \"\\t\\r\\b\\f\\/\\u00e9\\ud83d\\ude00\", [], {}] ").unwrap();
        assert_eq!(
            value,
            Value::List(vec![Value::Bool(false), Value::Bool(true), Value::Null, Value::Float(-150.0), Value::Int(7), Value::from("\t\r\u{8}\u{c}/é😀"), Value::List(vec![]), Value::Map(Map::new())])
        );
    }

    #[test]
    fn a_lone_high_surrogate_is_no_character_and_what_follows_is_kept() {
        // (The escape after it was once taken as its pair, losing that character)
        assert_eq!(read("\"\\ud800\\u0041\"").unwrap(), Value::from("\u{FFFD}A"));
        assert_eq!(read("\"\\ud800x\"").unwrap(), Value::from("\u{FFFD}x"));
        assert_eq!(read("\"\\udc00\"").unwrap(), Value::from("\u{FFFD}"));
    }

    #[test]
    fn a_u_escape_takes_only_hex_digits() {
        // (A sign was once read as part of the number: \u+041 was A)
        assert!(read("\"\\u+041\"").unwrap_err().contains("\\u escape it can't read"));
    }

    #[test]
    fn deep_nesting_is_refused_not_overflowed() {
        let deep = "[".repeat(1_000_000);
        assert!(read(&deep).unwrap_err().contains("nests deeper than 1024"));
        let allowed = format!("{}{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        assert!(read(&allowed).is_ok());
        assert!(read(&format!("{}1{}", "{\"a\":".repeat(2000), "}".repeat(2000))).is_err());
    }

    #[test]
    fn every_kind_of_value_is_written() {
        let date = crate::clock::Date::utc(0);
        let file = crate::value::FileInfo { name: "f".into(), path: "/x/f".into(), kind: crate::value::FileKind::File, size: 0, modified: None };
        let block = crate::parser::parse("echo hi").unwrap();
        let values = Value::List(vec![
            Value::Float(f64::NAN),
            Value::Float(2.5),
            Value::File(std::rc::Rc::new(file)),
            Value::Date(date),
            Value::Span(90.0),
            Value::Version(vec![1, 2]),
            Value::Block(std::rc::Rc::new(block)),
            Value::List(vec![]),
            Value::from("\r\t"),
        ]);
        assert_eq!(write(&values, false), format!("[null,2.5,{},\"1970-01-01T00:00:00.0000000+00:00\",\"00:01:30\",\"1.2\",\"echo hi\",[],\"\\r\\t\"]", quote(&path_text(std::path::Path::new("/x/f")))));
    }
}
