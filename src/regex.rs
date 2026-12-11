//! Proxy Terminal's own regular expressions, read as .NET reads them (PowerShell's -match, -replace, -split, [regex]
//! and Select-String are .NET's): a backtracking matcher over chars, with .NET's escapes, classes (subtraction too),
//! named groups, lookahead and lookbehind of any length, atomic groups, backreferences, lazy quantifiers and inline
//! options, and .NET's replacement syntax. A step budget stops a pattern that would backtrack without end.
//!
//! Positions given out (`Match::start`, `Match::end`) are byte offsets into the text, as `str` slicing takes them.

mod categories;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// Steps every search may take, plus [`STEPS_PER_BYTE`] for each byte of its text (so long texts can be searched,
/// while a pattern trying paths without end is stopped in a moment).
const BUDGET_BASE: u64 = 5_000_000;
const STEPS_PER_BYTE: u64 = 1_000;
/// The most instructions a pattern may become (counted repeats are written out, so `(a{1000}){1000}` is too many).
const MAX_PROGRAM: usize = 500_000;
/// The deepest groups may nest (the reader and compiler recurse into each).
const MAX_DEPTH: usize = 100;

/// Why a pattern can't be read, or why a match was stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    message: String,
    /// Where in the pattern it was found (in characters), when it was
    at: Option<usize>,
}

impl Error {
    fn at(message: impl Into<String>, at: usize) -> Error {
        Error { message: format!("{} (at character {})", message.into(), at + 1), at: Some(at) }
    }

    fn new(message: impl Into<String>) -> Error {
        Error { message: message.into(), at: None }
    }

    /// The error as .NET's Regex says it of `pattern`, as a translated PowerShell script shows it: `Invalid
    /// pattern '(' at offset 1. Not enough )'s.`
    pub fn dotnet_message(&self, pattern: &str) -> String {
        let end = pattern.chars().count();
        let after = self.at.map_or(end, |at| at + 1);
        let at_char = |i: usize| pattern.chars().nth(i).map(String::from).unwrap_or_default();
        let (offset, reason) = match &self.message {
            m if m.contains("not enough )'s") => (end, "Not enough )'s.".to_string()),
            m if m.contains("too many )'s") => (after, "Too many )'s.".to_string()),
            m if m.contains("class [...] isn't closed") => (end, "Unterminated [] set.".to_string()),
            m if m.contains("ends with a \\") => (end, "Illegal \\ at end of pattern.".to_string()),
            m if m.contains("nested quantifier") => (after, format!("Nested quantifier '{}'.", at_char(after - 1))),
            m if m.contains("follows nothing") => (after, format!("Quantifier '{}' following nothing.", at_char(after - 1))),
            m => (after, m.split(" (at character").next().unwrap_or(m).to_string()),
        };
        format!("Invalid pattern '{pattern}' at offset {offset}. {reason}")
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// Text as a pattern that matches it exactly, as .NET's `[regex]::Escape` writes it.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' | '*' | '+' | '?' | '|' | '{' | '[' | '(' | ')' | '^' | '$' | '.' | '#' | ' ' => {
                out.push('\\');
                out.push(c);
            }
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\x0C' => out.push_str("\\f"),
            _ => out.push(c),
        }
    }
    out
}

// ---- Characters and classes ----

/// A char as case-insensitive matching compares it (its simple lowercase).
fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

fn upper(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_uppercase();
    }
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

/// The number of a char's general category in [`categories::NAMES`], or `CN` when it's unassigned.
const CN: u8 = u8::MAX;

fn category(c: char) -> u8 {
    let code = c as u32;
    let table = &categories::RANGES;
    match table.binary_search_by(|&(first, last, _)| {
        if last < code {
            std::cmp::Ordering::Less
        } else if first > code {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    }) {
        Ok(at) => table[at].2,
        Err(_) => CN,
    }
}

fn category_number(name: &str) -> u8 {
    categories::NAMES.iter().position(|n| *n == name).map(|p| p as u8).unwrap_or(CN)
}

/// The categories a `\p{...}` name covers: a two-letter category, or a one-letter group of them.
fn categories_named(name: &str) -> Option<Vec<u8>> {
    if name == "Cn" {
        return Some(vec![CN]);
    }
    if name.len() == 2 && categories::NAMES.contains(&name) {
        return Some(vec![category_number(name)]);
    }
    if name.len() == 1 && "LMNPSZC".contains(name) {
        let mut found: Vec<u8> = categories::NAMES.iter().enumerate().filter(|(_, n)| n.starts_with(name)).map(|(i, _)| i as u8).collect();
        if name == "C" {
            found.push(CN);
        }
        return Some(found);
    }
    None
}

/// .NET's `\w`: letters, nonspacing marks, decimal digits and connector punctuation.
fn is_word(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    let cat = category(c);
    cat <= 4 || cat == 5 || cat == 8 || cat == 11
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit() || (!c.is_ascii() && category(c) == 8)
}

fn is_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0B' | '\x0C' | '\r' | ' ' | '\u{85}') || (!c.is_ascii() && matches!(category(c), 22..=24))
}

/// A char counted as a word's for `\b` (.NET counts the zero-width joiners too).
fn is_boundary_word(c: Option<char>) -> bool {
    c.is_some_and(|c| is_word(c) || c == '\u{200C}' || c == '\u{200D}')
}

#[derive(Debug, Clone, PartialEq)]
enum Class {
    Digit,
    Word,
    Space,
    Categories(Vec<u8>),
}

impl Class {
    fn has(&self, c: char) -> bool {
        match self {
            Class::Digit => is_digit(c),
            Class::Word => is_word(c),
            Class::Space => is_space(c),
            Class::Categories(cats) => cats.contains(&category(c)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Item {
    Range(char, char),
    Class(Class, bool),
}

/// A character class: its items, whether it's negated, and the class subtracted from it (`[a-z-[aeiou]]`).
#[derive(Debug, Clone, PartialEq)]
struct Set {
    negated: bool,
    items: Vec<Item>,
    minus: Option<Box<Set>>,
}

impl Set {
    fn of(class: Class, negated: bool) -> Set {
        Set { negated: false, items: vec![Item::Class(class, negated)], minus: None }
    }

    fn any_item(&self, c: char) -> bool {
        self.items.iter().any(|item| match item {
            Item::Range(a, b) => *a <= c && c <= *b,
            Item::Class(class, negated) => class.has(c) != *negated,
        })
    }

    fn has(&self, c: char, fold_case: bool) -> bool {
        // (Ignoring case, a char is in the class when any of its cases is, before the class is negated)
        let inside = self.any_item(c) || (fold_case && (self.any_item(fold(c)) || self.any_item(upper(c))));
        inside != self.negated && !self.minus.as_ref().is_some_and(|m| m.has(c, fold_case))
    }
}

// ---- The pattern read ----

#[derive(Debug, Clone, Copy, PartialEq)]
enum Assertion {
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
    TextEndOrNewline,
    Boundary,
    NotBoundary,
    SearchStart,
}

#[derive(Debug, Clone, PartialEq)]
enum GroupId {
    Number(usize),
    Name(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Empty,
    Char(char, bool),
    Set(Set, bool),
    Any(bool),
    Assert(Assertion),
    Group(Box<Node>, Option<GroupId>),
    Look { body: Box<Node>, behind: bool, negate: bool },
    Atomic(Box<Node>),
    Backref(GroupId, bool),
    /// `\10` and longer: a backreference when there's such a group, else an octal char (then digits), as .NET reads it.
    BackrefOrOctal(usize, String, bool),
    Repeat { body: Box<Node>, min: u32, max: Option<u32>, greedy: bool },
    Concat(Vec<Node>),
    Alt(Vec<Node>),
}

impl Node {
    /// Whether it can match without taking a char (a loop of it then checks it moved on).
    fn can_be_empty(&self) -> bool {
        match self {
            Node::Char(..) | Node::Set(..) | Node::Any(_) => false,
            Node::Empty | Node::Assert(_) | Node::Look { .. } | Node::Backref(..) | Node::BackrefOrOctal(..) => true,
            Node::Group(body, _) | Node::Atomic(body) => body.can_be_empty(),
            Node::Repeat { body, min, .. } => *min == 0 || body.can_be_empty(),
            Node::Concat(items) => items.iter().all(Node::can_be_empty),
            Node::Alt(alts) => alts.iter().any(Node::can_be_empty),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Flags {
    ignore_case: bool,
    multiline: bool,
    singleline: bool,
    extended: bool,
    explicit_capture: bool,
}

struct Parser {
    chars: Vec<char>,
    i: usize,
    depth: usize,
    next_number: usize,
    numbers: Vec<usize>,
    names: Vec<String>,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.i + ahead).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    /// With IgnorePatternWhitespace, spaces and `#` comments between parts are skipped.
    fn skip_space(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.i += 1;
            } else if c == '#' {
                while self.peek().is_some_and(|c| c != '\n') {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
    }

    fn alternation(&mut self, flags: Flags) -> Result<Node, Error> {
        let mut flags = flags;
        let mut alts = Vec::new();
        let mut items = Vec::new();
        loop {
            if flags.extended {
                self.skip_space();
            }
            match self.peek() {
                None | Some(')') => break,
                Some('|') => {
                    self.i += 1;
                    alts.push(concat(std::mem::take(&mut items)));
                    continue;
                }
                _ => {}
            }
            let Some(atom) = self.atom(&mut flags)? else { continue };
            let atom = self.quantified(atom, flags)?;
            items.push(atom);
        }
        alts.push(concat(items));
        Ok(if alts.len() == 1 { alts.pop().expect("one alternative") } else { Node::Alt(alts) })
    }

    /// Whether a `{` here starts a quantifier (`{n}`, `{n,}`, `{n,m}`); otherwise it's a literal brace.
    fn quantifier_brace(&self) -> bool {
        self.brace_at(self.i)
    }

    fn brace_at(&self, at: usize) -> bool {
        let mut j = at + 1;
        let digits = |j: &mut usize| {
            let from = *j;
            while self.chars.get(*j).is_some_and(char::is_ascii_digit) {
                *j += 1;
            }
            *j > from
        };
        if self.chars.get(at) != Some(&'{') || !digits(&mut j) {
            return false;
        }
        if self.chars.get(j) == Some(&',') {
            j += 1;
            digits(&mut j);
        }
        self.chars.get(j) == Some(&'}')
    }

    fn number(&mut self) -> Result<u32, Error> {
        let from = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        let text: String = self.chars[from..self.i].iter().collect();
        text.parse().map_err(|_| Error::at(format!("the count {text} is too large"), from))
    }

    fn quantified(&mut self, atom: Node, flags: Flags) -> Result<Node, Error> {
        if flags.extended {
            self.skip_space();
        }
        let at = self.i;
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') if self.quantifier_brace() => {
                self.i += 1;
                let min = self.number()?;
                let max = if self.eat(',') { if self.peek() == Some('}') { None } else { Some(self.number()?) } } else { Some(min) };
                if max.is_some_and(|m| m < min) {
                    return Err(Error::at(format!("{{{min},{}}} counts down; the first count must be the smaller", max.unwrap_or(0)), at));
                }
                (min, max)
            }
            _ => return Ok(atom),
        };
        // (Past the quantifier's char, or the } of its braces)
        self.i += 1;
        let greedy = !self.eat('?');
        if flags.extended {
            self.skip_space();
        }
        if matches!(self.peek(), Some('*' | '+' | '?')) || self.quantifier_brace() {
            return Err(Error::at("a quantifier follows another (nested quantifier)", self.i));
        }
        Ok(Node::Repeat { body: Box::new(atom), min, max, greedy })
    }

    /// One part of the pattern, or None for one that only sets options or is a comment.
    fn atom(&mut self, flags: &mut Flags) -> Result<Option<Node>, Error> {
        let at = self.i;
        let c = self.peek().expect("a char to read");
        self.i += 1;
        let node = match c {
            '(' => return self.group(flags, at),
            '[' => Node::Set(self.class(at)?, flags.ignore_case),
            '.' => Node::Any(flags.singleline),
            '^' => Node::Assert(if flags.multiline { Assertion::LineStart } else { Assertion::TextStart }),
            '$' => Node::Assert(if flags.multiline { Assertion::LineEnd } else { Assertion::TextEndOrNewline }),
            '\\' => self.escape(*flags, at)?,
            '*' | '+' | '?' => return Err(Error::at(format!("the quantifier {c} follows nothing"), at)),
            '{' if self.brace_at(at) => return Err(Error::at("the quantifier {...} follows nothing", at)),
            _ => literal(c, flags.ignore_case),
        };
        Ok(Some(node))
    }

    fn group_name(&mut self, close: char) -> Result<GroupId, Error> {
        let from = self.i;
        while self.peek().is_some_and(|c| c != close) {
            self.i += 1;
        }
        let name: String = self.chars[from..self.i].iter().collect();
        if !self.eat(close) {
            return Err(Error::at(format!("the group name has no closing {close}"), from));
        }
        if name.contains('-') {
            return Err(Error::at("balancing groups ((?<name1-name2>...)) aren't supported", from));
        }
        if name.is_empty() || !name.chars().all(is_word) {
            return Err(Error::at(format!("'{name}' isn't a group name (use letters, digits and _)"), from));
        }
        if name.chars().all(|c| c.is_ascii_digit()) {
            let number: usize = name.parse().map_err(|_| Error::at(format!("the group number {name} is too large"), from))?;
            if number == 0 {
                return Err(Error::at("group 0 is the whole match; capture groups are numbered from 1", from));
            }
            return Ok(GroupId::Number(number));
        }
        if name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(Error::at(format!("'{name}' isn't a group name (it can't start with a digit)"), from));
        }
        Ok(GroupId::Name(name))
    }

    fn group(&mut self, flags: &mut Flags, at: usize) -> Result<Option<Node>, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Error::at(format!("groups nest deeper than {MAX_DEPTH}"), at));
        }
        let mut inner = *flags;
        let node = if self.eat('?') {
            let kind_at = self.i;
            match self.peek() {
                Some('#') => {
                    while self.peek().is_some_and(|c| c != ')') {
                        self.i += 1;
                    }
                    if !self.eat(')') {
                        return Err(Error::at("the comment (?#...) isn't closed", at));
                    }
                    self.depth -= 1;
                    return Ok(None);
                }
                Some(':') => {
                    self.i += 1;
                    self.body(inner, at)?
                }
                Some('=' | '!') => {
                    let negate = self.peek() == Some('!');
                    self.i += 1;
                    Node::Look { body: Box::new(self.body(inner, at)?), behind: false, negate }
                }
                Some('>') => {
                    self.i += 1;
                    Node::Atomic(Box::new(self.body(inner, at)?))
                }
                Some('<') if matches!(self.peek_at(1), Some('=' | '!')) => {
                    let negate = self.peek_at(1) == Some('!');
                    self.i += 2;
                    Node::Look { body: Box::new(self.body(inner, at)?), behind: true, negate }
                }
                Some(open @ ('<' | '\'')) => {
                    self.i += 1;
                    let id = self.group_name(if open == '<' { '>' } else { '\'' })?;
                    match &id {
                        GroupId::Number(n) => self.numbers.push(*n),
                        GroupId::Name(name) if !self.names.contains(name) => self.names.push(name.clone()),
                        GroupId::Name(_) => {}
                    }
                    Node::Group(Box::new(self.body(inner, at)?), Some(id))
                }
                Some('(') => return Err(Error::at("conditional groups ((?(...)yes|no)) aren't supported", kind_at)),
                _ => {
                    // (Options: (?imnsx-imnsx) for the rest of this group, or (?imnsx-imnsx:...) for its own)
                    let mut on = true;
                    let mut any = false;
                    loop {
                        let Some(c) = self.peek() else {
                            return Err(Error::at("the group isn't closed", at));
                        };
                        self.i += 1;
                        match c {
                            '-' if on => on = false,
                            'i' => inner.ignore_case = on,
                            'm' => inner.multiline = on,
                            's' => inner.singleline = on,
                            'x' => inner.extended = on,
                            'n' => inner.explicit_capture = on,
                            ')' if any || !on => {
                                *flags = inner;
                                self.depth -= 1;
                                return Ok(None);
                            }
                            ':' => break,
                            _ => return Err(Error::at(format!("(?{c} isn't a group or option it knows"), kind_at)),
                        }
                        any = true;
                    }
                    self.body(inner, at)?
                }
            }
        } else if flags.explicit_capture {
            self.body(inner, at)?
        } else {
            self.next_number += 1;
            let number = self.next_number;
            Node::Group(Box::new(self.body(inner, at)?), Some(GroupId::Number(number)))
        };
        self.depth -= 1;
        Ok(Some(node))
    }

    /// A group's body and its closing `)`.
    fn body(&mut self, flags: Flags, at: usize) -> Result<Node, Error> {
        let node = self.alternation(flags)?;
        if !self.eat(')') {
            return Err(Error::at("the group opened here isn't closed (not enough )'s)", at));
        }
        Ok(node)
    }

    fn hex(&mut self, digits: usize, at: usize) -> Result<char, Error> {
        let text: String = self.chars.iter().skip(self.i).take(digits).collect();
        if text.chars().count() != digits || !text.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::at(format!("the escape needs {digits} hex digits"), at));
        }
        self.i += digits;
        let code = u32::from_str_radix(&text, 16).expect("hex digits");
        char::from_u32(code).ok_or_else(|| Error::at(format!("\\u{text} isn't a char on its own"), at))
    }

    fn octal(&mut self, first: char) -> char {
        let mut code = first.to_digit(8).unwrap_or(0);
        for _ in 0..2 {
            match self.peek().and_then(|c| c.to_digit(8)) {
                Some(d) => {
                    code = code * 8 + d;
                    self.i += 1;
                }
                None => break,
            }
        }
        char::from_u32(code & 0xFF).expect("a byte")
    }

    /// An escape that's one char (`\n`, `\x41`, `\cC`), or None when it's another kind.
    fn char_escape(&mut self, c: char, at: usize) -> Result<Option<char>, Error> {
        Ok(Some(match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\x0C',
            'v' => '\x0B',
            'e' => '\x1B',
            'a' => '\x07',
            'x' => self.hex(2, at)?,
            'u' => self.hex(4, at)?,
            'c' => match self.peek() {
                Some(l) if l.is_ascii_alphabetic() || ('@'..='_').contains(&l) => {
                    self.i += 1;
                    char::from(l.to_ascii_uppercase() as u8 ^ 0x40)
                }
                _ => return Err(Error::at("\\c needs a control letter after it (\\cA to \\cZ)", at)),
            },
            _ => return Ok(None),
        }))
    }

    /// A class escape (`\d`, `\p{Lu}`) as a set, or None when it's another kind.
    fn class_escape(&mut self, c: char, at: usize) -> Result<Option<Set>, Error> {
        Ok(Some(match c {
            'd' | 'D' => Set::of(Class::Digit, c == 'D'),
            'w' | 'W' => Set::of(Class::Word, c == 'W'),
            's' | 'S' => Set::of(Class::Space, c == 'S'),
            'p' | 'P' => {
                if !self.eat('{') {
                    return Err(Error::at(format!("\\{c} needs a category in braces, as \\{c}{{L}}"), at));
                }
                let from = self.i;
                while self.peek().is_some_and(|c| c != '}') {
                    self.i += 1;
                }
                let name: String = self.chars[from..self.i].iter().collect();
                if !self.eat('}') {
                    return Err(Error::at(format!("\\{c}{{ isn't closed with }}"), at));
                }
                let cats = categories_named(&name)
                    .ok_or_else(|| Error::at(format!("'{name}' isn't a Unicode category it knows (L, Lu, Ll, Nd, P, S, Z and the others)"), at))?;
                Set::of(Class::Categories(cats), c == 'P')
            }
            _ => return Ok(None),
        }))
    }

    fn escape(&mut self, flags: Flags, at: usize) -> Result<Node, Error> {
        let Some(c) = self.peek() else {
            return Err(Error::at("the pattern ends with a \\ escaping nothing", at));
        };
        self.i += 1;
        let fold_case = flags.ignore_case;
        if let Some(set) = self.class_escape(c, at)? {
            return Ok(Node::Set(set, fold_case));
        }
        if let Some(ch) = self.char_escape(c, at)? {
            return Ok(literal(ch, fold_case));
        }
        Ok(match c {
            'b' => Node::Assert(Assertion::Boundary),
            'B' => Node::Assert(Assertion::NotBoundary),
            'A' => Node::Assert(Assertion::TextStart),
            'z' => Node::Assert(Assertion::TextEnd),
            'Z' => Node::Assert(Assertion::TextEndOrNewline),
            'G' => Node::Assert(Assertion::SearchStart),
            'k' => match self.peek() {
                Some(open @ ('<' | '\'')) => {
                    self.i += 1;
                    Node::Backref(self.group_name(if open == '<' { '>' } else { '\'' })?, fold_case)
                }
                _ => return Err(Error::at("\\k needs a group name, as \\k<name>", at)),
            },
            '0' => literal(self.octal('0'), fold_case),
            '1'..='9' => {
                self.i -= 1;
                let from = self.i;
                let number = self.number()? as usize;
                if number <= 9 {
                    Node::Backref(GroupId::Number(number), fold_case)
                } else {
                    Node::BackrefOrOctal(number, self.chars[from..self.i].iter().collect(), fold_case)
                }
            }
            c if is_word(c) => return Err(Error::at(format!("\\{c} isn't an escape it knows"), at)),
            c => literal(c, fold_case),
        })
    }

    /// A `[...]` class, read after its `[`.
    fn class(&mut self, at: usize) -> Result<Set, Error> {
        let mut set = Set { negated: self.eat('^'), items: Vec::new(), minus: None };
        let mut first = true;
        loop {
            let Some(c) = self.peek() else {
                return Err(Error::at("the class [...] isn't closed", at));
            };
            let item_at = self.i;
            self.i += 1;
            if c == ']' && !first {
                return Ok(set);
            }
            if c == '-' && !first && self.peek() == Some('[') {
                self.i += 1;
                // (Each subtraction is read, matched and dropped by recursion, so its nesting is limited as groups are)
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return Err(Error::at(format!("class subtractions nest deeper than {MAX_DEPTH}"), item_at));
                }
                set.minus = Some(Box::new(self.class(item_at)?));
                self.depth -= 1;
                if !self.eat(']') {
                    return Err(Error::at("a subtraction [...-[...]] must be the last part of its class", self.i));
                }
                return Ok(set);
            }
            first = false;
            let start = match self.class_char(c, item_at)? {
                Ok(ch) => ch,
                Err(sub) => {
                    set.items.extend(sub.items);
                    if self.peek() == Some('-') && !matches!(self.peek_at(1), Some(']' | '[')) {
                        return Err(Error::at("a class such as \\d can't start a range", item_at));
                    }
                    continue;
                }
            };
            if self.peek() == Some('-') && self.peek_at(1).is_some_and(|n| n != ']' && n != '[') {
                self.i += 1;
                let end_at = self.i;
                let next = self.peek().expect("a char after -");
                self.i += 1;
                let end = match self.class_char(next, end_at)? {
                    Ok(ch) => ch,
                    Err(_) => return Err(Error::at("a class such as \\d can't end a range", end_at)),
                };
                if end < start {
                    return Err(Error::at(format!("the range [{start}-{end}] is in reverse order"), item_at));
                }
                set.items.push(Item::Range(start, end));
            } else {
                set.items.push(Item::Range(start, start));
            }
        }
    }

    /// A char in a class, or a class escape in it (`\d`, `\p{L}`).
    fn class_char(&mut self, c: char, at: usize) -> Result<Result<char, Set>, Error> {
        if c != '\\' {
            return Ok(Ok(c));
        }
        let Some(e) = self.peek() else {
            return Err(Error::at("the pattern ends with a \\ escaping nothing", at));
        };
        self.i += 1;
        if let Some(set) = self.class_escape(e, at)? {
            return Ok(Err(set));
        }
        if let Some(ch) = self.char_escape(e, at)? {
            return Ok(Ok(ch));
        }
        Ok(Ok(match e {
            'b' => '\x08',
            '0'..='7' => self.octal(e),
            e if is_word(e) => return Err(Error::at(format!("\\{e} isn't an escape it knows"), at)),
            e => e,
        }))
    }
}

fn literal(c: char, fold_case: bool) -> Node {
    Node::Char(if fold_case { fold(c) } else { c }, fold_case)
}

fn concat(mut items: Vec<Node>) -> Node {
    match items.len() {
        0 => Node::Empty,
        1 => items.pop().expect("one item"),
        _ => Node::Concat(items),
    }
}

// ---- The program ----

/// Whether compiling the node writes any step (an empty group, or a repeat of one, writes none).
fn writes_steps(node: &Node) -> bool {
    match node {
        Node::Empty => false,
        Node::Group(body, None) => writes_steps(body),
        Node::Concat(items) => items.iter().any(writes_steps),
        Node::Repeat { body, max, .. } => *max != Some(0) && writes_steps(body),
        _ => true,
    }
}

#[derive(Debug, Clone)]
enum Inst {
    Char { c: char, fold: bool, back: bool },
    Set { set: usize, fold: bool, back: bool },
    Any { newline: bool, back: bool },
    Assert(Assertion),
    /// Try the first, and the second when that fails.
    Split(usize, usize),
    Jmp(usize),
    /// A group opens here (its start is kept until it closes).
    Open(usize),
    Close { group: usize, back: bool },
    Backref { group: usize, fold: bool, back: bool },
    /// Lookaround: its body follows, ending in `Done`; `next` is after it.
    Look { negate: bool, next: usize },
    Atomic { next: usize },
    /// A loop that can match empty keeps where its pass began, and ends when a pass takes nothing.
    Mark(usize),
    Moved { slot: usize, exit: usize },
    Done,
}

struct Compiler<'a> {
    insts: Vec<Inst>,
    sets: Vec<Set>,
    numbers: &'a HashMap<String, usize>,
    groups: usize,
    marks: usize,
}

impl Compiler<'_> {
    fn push(&mut self, inst: Inst) -> Result<usize, Error> {
        if self.insts.len() >= MAX_PROGRAM {
            return Err(Error::new("the pattern is too large (its counted repeats write out too many steps)"));
        }
        self.insts.push(inst);
        Ok(self.insts.len() - 1)
    }

    fn group_number(&self, id: &GroupId) -> Result<usize, Error> {
        match id {
            GroupId::Number(n) if *n < self.groups => Ok(*n),
            GroupId::Number(n) => Err(Error::new(format!("there's no group {n} for a reference to it"))),
            GroupId::Name(name) => self.numbers.get(name).copied().ok_or_else(|| Error::new(format!("there's no group named '{name}' for a reference to it"))),
        }
    }

    fn compile(&mut self, node: &Node, back: bool) -> Result<(), Error> {
        match node {
            Node::Empty => {}
            Node::Char(c, fold) => {
                self.push(Inst::Char { c: *c, fold: *fold, back })?;
            }
            Node::Set(set, fold) => {
                self.sets.push(set.clone());
                self.push(Inst::Set { set: self.sets.len() - 1, fold: *fold, back })?;
            }
            Node::Any(newline) => {
                self.push(Inst::Any { newline: *newline, back })?;
            }
            Node::Assert(a) => {
                self.push(Inst::Assert(*a))?;
            }
            Node::Group(body, id) => match id {
                None => self.compile(body, back)?,
                Some(id) => {
                    let group = self.group_number(id)?;
                    self.push(Inst::Open(group))?;
                    self.compile(body, back)?;
                    self.push(Inst::Close { group, back })?;
                }
            },
            Node::Look { body, behind, negate } => {
                let at = self.push(Inst::Look { negate: *negate, next: 0 })?;
                // (A lookbehind's body is matched right to left, from where it stands, as .NET matches one)
                self.compile(body, *behind)?;
                self.push(Inst::Done)?;
                let end = self.insts.len();
                self.insts[at] = Inst::Look { negate: *negate, next: end };
            }
            Node::Atomic(body) => {
                let at = self.push(Inst::Atomic { next: 0 })?;
                self.compile(body, back)?;
                self.push(Inst::Done)?;
                let end = self.insts.len();
                self.insts[at] = Inst::Atomic { next: end };
            }
            Node::Backref(id, fold) => {
                let group = self.group_number(id)?;
                self.push(Inst::Backref { group, fold: *fold, back })?;
            }
            Node::BackrefOrOctal(number, digits, fold) => {
                if *number < self.groups {
                    self.push(Inst::Backref { group: *number, fold: *fold, back })?;
                } else {
                    let octal: String = digits.chars().take(3).take_while(|d| d.is_digit(8)).collect();
                    if octal.is_empty() {
                        return Err(Error::new(format!("there's no group {number} for a reference to it")));
                    }
                    let code = u32::from_str_radix(&octal, 8).expect("octal digits") & 0xFF;
                    let chars: Vec<Node> = std::iter::once(char::from_u32(code).expect("a byte")).chain(digits.chars().skip(octal.len())).map(|c| literal(c, *fold)).collect();
                    self.compile(&Node::Concat(chars), back)?;
                }
            }
            Node::Concat(items) => {
                if back {
                    for item in items.iter().rev() {
                        self.compile(item, back)?;
                    }
                } else {
                    for item in items {
                        self.compile(item, back)?;
                    }
                }
            }
            Node::Alt(alts) => {
                let mut jumps = Vec::new();
                for (i, alt) in alts.iter().enumerate() {
                    if i + 1 == alts.len() {
                        self.compile(alt, back)?;
                    } else {
                        let split = self.push(Inst::Split(0, 0))?;
                        self.compile(alt, back)?;
                        jumps.push(self.push(Inst::Jmp(0))?);
                        let next = self.insts.len();
                        self.insts[split] = Inst::Split(split + 1, next);
                    }
                }
                let end = self.insts.len();
                for jump in jumps {
                    self.insts[jump] = Inst::Jmp(end);
                }
            }
            // (A body that writes no steps, as `(?:)` doesn't, repeats to nothing: its counts, however large, aren't
            // looped through)
            Node::Repeat { body, .. } if !writes_steps(body) => {}
            Node::Repeat { body, min, max, greedy } => {
                for _ in 0..*min {
                    self.compile(body, back)?;
                }
                let split = |at: usize, exit: usize| if *greedy { Inst::Split(at + 1, exit) } else { Inst::Split(exit, at + 1) };
                match max {
                    None => {
                        let top = self.push(Inst::Split(0, 0))?;
                        let empty = body.can_be_empty();
                        let slot = self.marks;
                        if empty {
                            self.marks += 1;
                            self.push(Inst::Mark(slot))?;
                        }
                        self.compile(body, back)?;
                        let check = if empty { Some(self.push(Inst::Moved { slot, exit: 0 })?) } else { None };
                        self.push(Inst::Jmp(top))?;
                        let exit = self.insts.len();
                        self.insts[top] = split(top, exit);
                        if let Some(check) = check {
                            self.insts[check] = Inst::Moved { slot, exit };
                        }
                    }
                    Some(max) => {
                        let mut splits = Vec::new();
                        for _ in *min..*max {
                            splits.push(self.push(Inst::Split(0, 0))?);
                            self.compile(body, back)?;
                        }
                        let exit = self.insts.len();
                        for at in splits {
                            self.insts[at] = split(at, exit);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

// ---- Matching ----

enum Undo {
    Alt(usize, usize),
    Slot(usize, Option<usize>),
    All(Vec<Option<usize>>),
}

struct Search<'a> {
    inner: &'a Inner,
    text: &'a str,
    start: usize,
    steps: u64,
    budget: u64,
}

fn next_char(text: &str, pos: usize, back: bool) -> Option<(char, usize)> {
    if back {
        text[..pos].chars().next_back().map(|c| (c, pos - c.len_utf8()))
    } else {
        text[pos..].chars().next().map(|c| (c, pos + c.len_utf8()))
    }
}

impl Search<'_> {
    fn assert(&self, a: Assertion, pos: usize) -> bool {
        let text = self.text;
        let before = text[..pos].chars().next_back();
        let after = text[pos..].chars().next();
        match a {
            Assertion::LineStart => pos == 0 || before == Some('\n'),
            Assertion::LineEnd => pos == text.len() || after == Some('\n'),
            Assertion::TextStart => pos == 0,
            Assertion::TextEnd => pos == text.len(),
            Assertion::TextEndOrNewline => pos == text.len() || (pos + 1 == text.len() && after == Some('\n')),
            Assertion::Boundary => is_boundary_word(before) != is_boundary_word(after),
            Assertion::NotBoundary => is_boundary_word(before) == is_boundary_word(after),
            Assertion::SearchStart => pos == self.start,
        }
    }

    /// Where a backreference's text ends, matched from `pos` (backward for lookbehind).
    fn backref(&self, captured: &str, pos: usize, fold_case: bool, back: bool) -> Option<usize> {
        let same = |a: char, b: char| a == b || (fold_case && fold(a) == fold(b));
        let mut pos = pos;
        if back {
            for want in captured.chars().rev() {
                let (c, next) = next_char(self.text, pos, true)?;
                if !same(c, want) {
                    return None;
                }
                pos = next;
            }
        } else {
            for want in captured.chars() {
                let (c, next) = next_char(self.text, pos, false)?;
                if !same(c, want) {
                    return None;
                }
                pos = next;
            }
        }
        Some(pos)
    }

    /// Runs the program from `pc` at `pos`: where it ends when it matches, with the groups in `slots`.
    fn run(&mut self, pc: usize, pos: usize, slots: &mut Vec<Option<usize>>) -> Result<Option<usize>, Error> {
        let inner = self.inner;
        let groups = inner.groups;
        let mut undo: Vec<Undo> = Vec::new();
        let (mut pc, mut pos) = (pc, pos);
        loop {
            self.steps += 1;
            if self.steps > self.budget {
                return Err(Error {
                    message: format!(
                        "matching '{}' took over {} steps, so it was stopped (a pattern that can match the same text in many ways, as (a+)+ can, tries paths without end)",
                        inner.pattern, self.budget
                    ),
                    at: None,
                });
            }
            let ok = match &inner.program[pc] {
                Inst::Char { c, fold: fold_case, back } => match next_char(self.text, pos, *back) {
                    Some((ch, next)) if ch == *c || (*fold_case && fold(ch) == *c) => {
                        pos = next;
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Set { set, fold, back } => match next_char(self.text, pos, *back) {
                    Some((ch, next)) if inner.sets[*set].has(ch, *fold) => {
                        pos = next;
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Any { newline, back } => match next_char(self.text, pos, *back) {
                    Some((ch, next)) if *newline || ch != '\n' => {
                        pos = next;
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Assert(a) => {
                    pc += 1;
                    self.assert(*a, pos)
                }
                Inst::Split(first, second) => {
                    undo.push(Undo::Alt(*second, pos));
                    pc = *first;
                    true
                }
                Inst::Jmp(to) => {
                    pc = *to;
                    true
                }
                Inst::Open(group) => {
                    let slot = 2 * groups + group;
                    undo.push(Undo::Slot(slot, slots[slot]));
                    slots[slot] = Some(pos);
                    pc += 1;
                    true
                }
                Inst::Close { group, back } => {
                    let opened = slots[2 * groups + group];
                    let (start, end) = if *back { (Some(pos), opened) } else { (opened, Some(pos)) };
                    undo.push(Undo::Slot(2 * group, slots[2 * group]));
                    undo.push(Undo::Slot(2 * group + 1, slots[2 * group + 1]));
                    slots[2 * group] = start;
                    slots[2 * group + 1] = end;
                    pc += 1;
                    true
                }
                Inst::Backref { group, fold, back } => match (slots[2 * group], slots[2 * group + 1]) {
                    (Some(start), Some(end)) => match self.backref(&self.text[start..end], pos, *fold, *back) {
                        Some(next) => {
                            pos = next;
                            pc += 1;
                            true
                        }
                        None => false,
                    },
                    // (A reference to a group that hasn't matched fails, as .NET's does)
                    _ => false,
                },
                Inst::Look { negate, next } => {
                    let (negate, next) = (*negate, *next);
                    let kept = slots.clone();
                    let found = self.run(pc + 1, pos, slots)?.is_some();
                    if found != negate {
                        if negate {
                            *slots = kept;
                        } else {
                            undo.push(Undo::All(kept));
                        }
                        pc = next;
                        true
                    } else {
                        *slots = kept;
                        false
                    }
                }
                Inst::Atomic { next } => {
                    let next = *next;
                    let kept = slots.clone();
                    match self.run(pc + 1, pos, slots)? {
                        Some(end) => {
                            undo.push(Undo::All(kept));
                            pos = end;
                            pc = next;
                            true
                        }
                        None => {
                            *slots = kept;
                            false
                        }
                    }
                }
                Inst::Mark(mark) => {
                    let slot = 3 * groups + mark;
                    undo.push(Undo::Slot(slot, slots[slot]));
                    slots[slot] = Some(pos);
                    pc += 1;
                    true
                }
                Inst::Moved { slot, exit } => {
                    pc = if slots[3 * groups + slot] == Some(pos) { *exit } else { pc + 1 };
                    true
                }
                Inst::Done => return Ok(Some(pos)),
            };
            if !ok {
                loop {
                    match undo.pop() {
                        None => return Ok(None),
                        Some(Undo::Alt(to, at)) => {
                            pc = to;
                            pos = at;
                            break;
                        }
                        Some(Undo::Slot(slot, value)) => slots[slot] = value,
                        Some(Undo::All(kept)) => *slots = kept,
                    }
                }
            }
        }
    }
}

// ---- The API ----

struct Inner {
    pattern: String,
    program: Vec<Inst>,
    sets: Vec<Set>,
    groups: usize,
    slots: usize,
    names: Vec<Option<String>>,
    numbers: HashMap<String, usize>,
    /// The char every match starts with, when the pattern begins with one (to skip ahead to it).
    first: Option<char>,
    /// Whether the pattern starts with `\A` (or `^` without Multiline), so only the text's start can match.
    anchored: bool,
}

/// A regular expression, read as .NET reads one. Cloning it is cheap.
#[derive(Clone)]
pub struct Regex {
    inner: Arc<Inner>,
}

impl fmt::Debug for Regex {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Regex({:?})", self.inner.pattern)
    }
}

/// A match's text and where it is (byte offsets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match<'t> {
    text: &'t str,
    start: usize,
    end: usize,
}

impl<'t> Match<'t> {
    pub fn as_str(&self) -> &'t str {
        &self.text[self.start..self.end]
    }

    pub fn start(&self) -> usize {
        self.start
    }

    pub fn end(&self) -> usize {
        self.end
    }

    pub fn range(&self) -> std::ops::Range<usize> {
        self.start..self.end
    }

    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// A match's groups, by number (0 the whole match) and name.
#[derive(Clone)]
pub struct Captures<'t> {
    text: &'t str,
    slots: Vec<Option<usize>>,
    inner: Arc<Inner>,
}

impl fmt::Debug for Captures<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_list().entries(self.iter().map(|m| m.map(|m| m.as_str()))).finish()
    }
}

impl<'t> Captures<'t> {
    pub fn get(&self, i: usize) -> Option<Match<'t>> {
        match (self.slots.get(2 * i).copied().flatten(), self.slots.get(2 * i + 1).copied().flatten()) {
            (Some(start), Some(end)) => Some(Match { text: self.text, start, end }),
            _ => None,
        }
    }

    /// A group by name (or by number written as text, as .NET's Groups["1"] reads).
    pub fn name(&self, name: &str) -> Option<Match<'t>> {
        match self.inner.numbers.get(name) {
            Some(n) => self.get(*n),
            None => name.parse().ok().and_then(|n| self.get(n)),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Option<Match<'t>>> + '_ {
        (0..self.len()).map(|i| self.get(i))
    }

    pub fn len(&self) -> usize {
        self.inner.groups
    }

    pub fn is_empty(&self) -> bool {
        false
    }
}

/// Every match's groups, in order (an error ends it).
pub struct CapturesIter<'r, 't> {
    regex: &'r Regex,
    text: &'t str,
    at: usize,
    done: bool,
    /// The steps every search so far took, which share the text's one budget.
    steps: u64,
}

impl<'t> Iterator for CapturesIter<'_, 't> {
    type Item = Result<Captures<'t>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done || self.at > self.text.len() {
            return None;
        }
        match self.regex.captures_counted(self.text, self.at, &mut self.steps) {
            Err(e) => {
                self.done = true;
                Some(Err(e))
            }
            Ok(None) => {
                self.done = true;
                None
            }
            Ok(Some(found)) => {
                let whole = found.get(0).expect("a match has its whole");
                // (After an empty match the next search starts a char on, as .NET's does; after another, at its end)
                self.at = if whole.is_empty() { whole.end() + self.text[whole.end()..].chars().next().map_or(1, char::len_utf8) } else { whole.end() };
                Some(Ok(found))
            }
        }
    }
}

/// A .NET replacement read: its literal text and the groups and parts of the input it puts in.
enum Piece {
    Text(String),
    Group(usize),
    Before,
    After,
    Input,
}

impl Regex {
    /// Reads a pattern, as .NET's `[regex]::new(pattern)` does.
    pub fn new(pattern: &str) -> Result<Regex, Error> {
        let mut parser = Parser { chars: pattern.chars().collect(), i: 0, depth: 0, next_number: 0, numbers: Vec::new(), names: Vec::new() };
        let node = parser.alternation(Flags::default())?;
        if parser.i < parser.chars.len() {
            return Err(Error::at("there's a ) with no group to close (too many )'s)", parser.i));
        }
        // (Groups are numbered as .NET numbers them: those without names first, then the named ones in order)
        let mut taken: Vec<usize> = parser.numbers.clone();
        taken.extend(1..=parser.next_number);
        let mut numbers = HashMap::new();
        let mut next = taken.iter().copied().max().unwrap_or(0) + 1;
        for name in &parser.names {
            while taken.contains(&next) {
                next += 1;
            }
            numbers.insert(name.clone(), next);
            taken.push(next);
        }
        let groups = taken.iter().copied().max().unwrap_or(0) + 1;
        let mut names = vec![None; groups];
        for (name, n) in &numbers {
            names[*n] = Some(name.clone());
        }
        let mut compiler = Compiler { insts: Vec::new(), sets: Vec::new(), numbers: &numbers, groups, marks: 0 };
        compiler.compile(&Node::Group(Box::new(node), Some(GroupId::Number(0))), false)?;
        compiler.push(Inst::Done)?;
        let (program, sets, marks) = (compiler.insts, compiler.sets, compiler.marks);
        let after_open = program.get(1);
        let first = match after_open {
            Some(Inst::Char { c, fold: false, back: false }) => Some(*c),
            _ => None,
        };
        let anchored = matches!(after_open, Some(Inst::Assert(Assertion::TextStart)));
        let inner = Inner { pattern: pattern.to_string(), program, sets, groups, slots: 3 * groups + marks, names, numbers, first, anchored };
        Ok(Regex { inner: Arc::new(inner) })
    }

    pub fn as_str(&self) -> &str {
        &self.inner.pattern
    }

    /// The groups' count, the whole match (0) included.
    pub fn captures_len(&self) -> usize {
        self.inner.groups
    }

    /// Each group's name by number (None for the whole match and groups without one).
    pub fn capture_names(&self) -> impl Iterator<Item = Option<&str>> + '_ {
        self.inner.names.iter().map(Option::as_deref)
    }

    /// The first match's groups from byte `start` on (`\G` matching there).
    pub fn captures_at<'t>(&self, text: &'t str, start: usize) -> Result<Option<Captures<'t>>, Error> {
        let mut steps = 0;
        self.captures_counted(text, start, &mut steps)
    }

    /// [`Regex::captures_at`] with the steps already taken on this text counted in, so every search of one text
    /// (as an iteration's) shares one budget, and a pattern just under it on each match can't run on without end.
    fn captures_counted<'t>(&self, text: &'t str, start: usize, steps: &mut u64) -> Result<Option<Captures<'t>>, Error> {
        let inner = &*self.inner;
        if !text.is_char_boundary(start) {
            return Err(Error::new(format!("the search start {start} isn't at a char of the text")));
        }
        let budget = BUDGET_BASE + STEPS_PER_BYTE * text.len() as u64;
        let mut search = Search { inner, text, start, steps: *steps, budget };
        let mut slots = vec![None; inner.slots];
        let mut at = start;
        let found = loop {
            if inner.anchored && at > 0 {
                break Ok(None);
            }
            if let Some(c) = inner.first {
                match text[at..].find(c) {
                    Some(skip) => at += skip,
                    None => break Ok(None),
                }
            }
            match search.run(0, at, &mut slots) {
                Err(e) => break Err(e),
                Ok(Some(_)) => {
                    slots.truncate(2 * inner.groups);
                    break Ok(Some(Captures { text, slots, inner: self.inner.clone() }));
                }
                Ok(None) => {}
            }
            match text[at..].chars().next() {
                Some(c) => at += c.len_utf8(),
                None => break Ok(None),
            }
        };
        *steps = search.steps;
        found
    }

    pub fn captures<'t>(&self, text: &'t str) -> Result<Option<Captures<'t>>, Error> {
        self.captures_at(text, 0)
    }

    pub fn find<'t>(&self, text: &'t str) -> Result<Option<Match<'t>>, Error> {
        Ok(self.captures(text)?.and_then(|c| c.get(0)))
    }

    pub fn is_match(&self, text: &str) -> Result<bool, Error> {
        Ok(self.captures(text)?.is_some())
    }

    pub fn captures_iter<'r, 't>(&'r self, text: &'t str) -> CapturesIter<'r, 't> {
        CapturesIter { regex: self, text, at: 0, done: false, steps: 0 }
    }

    /// Every match's groups, or the error that stopped the search.
    pub fn captures_all<'t>(&self, text: &'t str) -> Result<Vec<Captures<'t>>, Error> {
        self.captures_iter(text).collect()
    }

    pub fn find_iter<'r, 't>(&'r self, text: &'t str) -> impl Iterator<Item = Result<Match<'t>, Error>> + 'r
    where
        't: 'r,
    {
        self.captures_iter(text).map(|c| c.map(|c| c.get(0).expect("a match has its whole")))
    }

    /// Reads a .NET replacement: `$1`, `${name}`, `$&`, `` $` ``, `$'`, `$+`, `$_` and `$$` (any other `$` is itself).
    fn replacement(&self, to: &str) -> Vec<Piece> {
        let chars: Vec<char> = to.chars().collect();
        let mut pieces = Vec::new();
        let mut text = String::new();
        let mut i = 0;
        fn put(pieces: &mut Vec<Piece>, text: &mut String, piece: Piece) {
            if !text.is_empty() {
                pieces.push(Piece::Text(std::mem::take(text)));
            }
            pieces.push(piece);
        }
        while i < chars.len() {
            if chars[i] != '$' {
                text.push(chars[i]);
                i += 1;
                continue;
            }
            match chars.get(i + 1) {
                Some('$') => {
                    text.push('$');
                    i += 2;
                }
                Some('&') => {
                    put(&mut pieces, &mut text, Piece::Group(0));
                    i += 2;
                }
                Some('`') => {
                    put(&mut pieces, &mut text, Piece::Before);
                    i += 2;
                }
                Some('\'') => {
                    put(&mut pieces, &mut text, Piece::After);
                    i += 2;
                }
                Some('+') => {
                    put(&mut pieces, &mut text, Piece::Group(self.inner.groups - 1));
                    i += 2;
                }
                Some('_') => {
                    put(&mut pieces, &mut text, Piece::Input);
                    i += 2;
                }
                Some(c) if c.is_ascii_digit() => {
                    let digits: String = chars[i + 1..].iter().take_while(|c| c.is_ascii_digit()).collect();
                    match digits.parse::<usize>() {
                        Ok(n) if n < self.inner.groups => {
                            put(&mut pieces, &mut text, Piece::Group(n));
                            i += 1 + digits.len();
                        }
                        // (A number that isn't a group is literal text, as .NET takes it)
                        _ => {
                            text.push('$');
                            i += 1;
                        }
                    }
                }
                Some('{') => {
                    let end = chars[i..].iter().position(|c| *c == '}').map(|p| p + i);
                    let name: Option<String> = end.map(|end| chars[i + 2..end].iter().collect());
                    let group = name.as_deref().and_then(|name| match self.inner.numbers.get(name) {
                        Some(n) => Some(*n),
                        None => name.parse::<usize>().ok().filter(|n| *n < self.inner.groups && name.chars().all(|c| c.is_ascii_digit())),
                    });
                    match (group, end) {
                        (Some(n), Some(end)) => {
                            put(&mut pieces, &mut text, Piece::Group(n));
                            i = end + 1;
                        }
                        _ => {
                            text.push('$');
                            i += 1;
                        }
                    }
                }
                _ => {
                    text.push('$');
                    i += 1;
                }
            }
        }
        if !text.is_empty() {
            pieces.push(Piece::Text(text));
        }
        pieces
    }

    /// The text with its first `limit` matches (every one when 0) replaced, the replacement written as .NET's.
    pub fn replacen(&self, text: &str, limit: usize, to: &str) -> Result<String, Error> {
        let pieces = self.replacement(to);
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for (n, found) in self.captures_iter(text).enumerate() {
            if limit > 0 && n >= limit {
                break;
            }
            let found = found?;
            let whole = found.get(0).expect("a match has its whole");
            out.push_str(&text[last..whole.start()]);
            for piece in &pieces {
                match piece {
                    Piece::Text(t) => out.push_str(t),
                    Piece::Group(g) => out.push_str(found.get(*g).map_or("", |m| m.as_str())),
                    Piece::Before => out.push_str(&text[..whole.start()]),
                    Piece::After => out.push_str(&text[whole.end()..]),
                    Piece::Input => out.push_str(text),
                }
            }
            last = whole.end();
        }
        out.push_str(&text[last..]);
        Ok(out)
    }

    pub fn replace_all(&self, text: &str, to: &str) -> Result<String, Error> {
        self.replacen(text, 0, to)
    }

    /// The text split at each match, with the groups each match captured between the parts, as .NET's
    /// `[regex]::Split` gives them.
    pub fn split<'t>(&self, text: &'t str) -> Result<Vec<&'t str>, Error> {
        let mut parts = Vec::new();
        let mut last = 0;
        for found in self.captures_iter(text) {
            let found = found?;
            let whole = found.get(0).expect("a match has its whole");
            parts.push(&text[last..whole.start()]);
            parts.extend(found.iter().skip(1).flatten().map(|m| m.as_str()));
            last = whole.end();
        }
        parts.push(&text[last..]);
        Ok(parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn re(pattern: &str) -> Regex {
        Regex::new(pattern).unwrap_or_else(|e| panic!("{pattern}: {e}"))
    }

    fn all(pattern: &str, text: &str) -> Vec<String> {
        re(pattern).find_iter(text).map(|m| m.unwrap().as_str().to_string()).collect()
    }

    fn first(pattern: &str, text: &str) -> Option<String> {
        re(pattern).find(text).unwrap().map(|m| m.as_str().to_string())
    }

    fn is(pattern: &str, text: &str) -> bool {
        re(pattern).is_match(text).unwrap()
    }

    fn group(pattern: &str, text: &str, i: usize) -> Option<String> {
        re(pattern).captures(text).unwrap().and_then(|c| c.get(i)).map(|m| m.as_str().to_string())
    }

    fn replace(pattern: &str, text: &str, to: &str) -> String {
        re(pattern).replace_all(text, to).unwrap()
    }

    fn error(pattern: &str) -> String {
        Regex::new(pattern).unwrap_err().to_string()
    }

    #[test]
    fn literals_and_dot() {
        assert!(is("abc", "xxabcxx"));
        assert!(!is("abd", "xxabcxx"));
        assert_eq!(first("a.c", "abc a\nc"), Some("abc".into()));
        assert_eq!(all("a.c", "a\nc"), Vec::<String>::new());
        assert_eq!(all("(?s)a.c", "a\nc"), vec!["a\nc"]);
        assert!(is("", "anything"));
        assert_eq!(first("é.", "caféx"), Some("éx".into()));
    }

    #[test]
    fn class_escapes() {
        assert_eq!(all(r"\d+", "a12b345"), vec!["12", "345"]);
        assert_eq!(all(r"\d", "٣4"), vec!["٣", "4"]);
        assert_eq!(all(r"\w+", "héllo wörld_1 !"), vec!["héllo", "wörld_1"]);
        assert_eq!(all(r"\s+", "a \t\nb\u{A0}c"), vec![" \t\n", "\u{A0}"]);
        assert_eq!(all(r"\D+", "a1b"), vec!["a", "b"]);
        assert_eq!(all(r"\W+", "a, b"), vec![", "]);
        assert_eq!(all(r"\S+", " ab c "), vec!["ab", "c"]);
    }

    #[test]
    fn char_escapes() {
        assert!(is(r"a\nb", "a\nb"));
        assert!(is(r"\t\r\e\0", "\t\r\x1B\0"));
        assert!(is(r"\x41é", "Aé"));
        assert!(is(r"\cC", "\x03"));
        assert!(is(r"\cc", "\x03"));
        assert!(is(r"\.\*\+\?\(\)\[\]\{\}\|\^\$\\\ \#", ".*+?()[]{}|^$\\ #"));
        assert!(is(r"\101", "A"));
        assert!(is(r"\0101", "\x08\x31"));
        assert!(is(r"(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)\10", "abcdefghijj"));
        assert!(is(r"\18", "\x018"));
        assert!(error(r"\81").contains("no group 81"));
        assert!(error(r"\q").contains("isn't an escape"));
        assert!(error(r"\x4").contains("hex digits"));
        assert!(error("a\\").contains("escaping nothing"));
    }

    #[test]
    fn unicode_categories() {
        assert_eq!(all(r"\p{Lu}+", "abcDEFghiÉ"), vec!["DEF", "É"]);
        assert_eq!(all(r"\p{L}+", "1abc2δ3"), vec!["abc", "δ"]);
        assert_eq!(all(r"\P{L}+", "1abc23"), vec!["1", "23"]);
        assert_eq!(all(r"\p{Nd}", "a1٢"), vec!["1", "٢"]);
        assert_eq!(all(r"\p{P}", "a,b.c!"), vec![",", ".", "!"]);
        assert_eq!(all(r"\p{Sc}", "$5 €6"), vec!["$", "€"]);
        assert_eq!(all(r"\p{Zs}", "a b\u{3000}c"), vec![" ", "\u{3000}"]);
        assert!(is(r"\p{Cn}", "\u{378}"));
        assert!(is(r"\p{C}", "\u{378}"));
        assert!(is(r"[\p{Ll}\d]", "x"));
        assert!(error(r"\p{Bogus}").contains("isn't a Unicode category"));
        assert!(error(r"\pL").contains("braces"));
    }

    #[test]
    fn classes() {
        assert_eq!(all("[a-c]+", "xabcay"), vec!["abca"]);
        assert_eq!(all("[^a-c]+", "xabcay"), vec!["x", "y"]);
        assert_eq!(all("[-a]+", "b-a-c"), vec!["-a-"]);
        assert_eq!(all("[a-]+", "b-a-c"), vec!["-a-"]);
        assert_eq!(all("[]a]+", "b]a]c"), vec!["]a]"]);
        assert_eq!(all(r"[\d.]+", "v1.25!"), vec!["1.25"]);
        assert_eq!(all(r"[\w-]+", "a-b c"), vec!["a-b", "c"]);
        assert_eq!(all(r"[\b]", "a\x08b"), vec!["\x08"]);
        assert_eq!(all(r"[\x41-\x43]+", "ABCD"), vec!["ABC"]);
        assert_eq!(all(r"[^\s]+", "a b"), vec!["a", "b"]);
        assert!(error("[z-a]").contains("reverse order"));
        assert!(error("[abc").contains("isn't closed"));
        assert!(error(r"[\d-z]").contains("can't start a range"));
    }

    #[test]
    fn class_subtraction() {
        // (.NET's documented examples: consonants, and word chars that aren't digits)
        assert_eq!(all("[a-z-[aeiou]]+", "education"), vec!["d", "c", "t", "n"]);
        assert_eq!(all(r"^[\w-[\d]]+$", "abc"), vec!["abc"]);
        assert!(!is(r"^[\w-[\d]]+$", "ab1"));
        assert_eq!(all("[0-9-[2-4]]+", "0123456"), vec!["01", "56"]);
        assert_eq!(all("[a-z-[d-w-[m-o]]]+", "abcmnoxyz"), vec!["abcmnoxyz"]);
        assert!(!is("[a-z-[d-w-[m-o]]]", "e"));
        assert!(error("[a-z-[aeiou]x]").contains("last part"));
    }

    #[test]
    fn anchors_and_multiline() {
        assert!(is("^abc$", "abc"));
        assert!(is("^abc$", "abc\n"));
        assert!(!is("^abc$", "abc\n\n"));
        assert_eq!(all("^\\w+", "one\ntwo"), vec!["one"]);
        assert_eq!(all("(?m)^\\w+", "one\ntwo\nthree"), vec!["one", "two", "three"]);
        assert_eq!(all("(?m)\\w+$", "one\ntwo\nthree"), vec!["one", "two", "three"]);
        assert_eq!(all("\\w+$", "one\ntwo"), vec!["two"]);
        assert!(is(r"\Aab", "abc"));
        assert!(!is(r"\Abc", "abc"));
        assert!(is(r"bc\z", "abc"));
        assert!(!is(r"bc\z", "abc\n"));
        assert!(is(r"bc\Z", "abc\n"));
        assert!(!is(r"(?m)\Abc", "a\nbc"));
    }

    #[test]
    fn word_boundaries() {
        assert_eq!(all(r"\bcat\b", "cat concat cat."), vec!["cat", "cat"]);
        assert_eq!(all(r"\Bcat", "cat concat"), vec!["cat"]);
        assert_eq!(re(r"\Bcat").find("cat concat").unwrap().unwrap().start(), 7);
        assert!(is(r"\bé", " é"));
    }

    #[test]
    fn search_start_anchor() {
        // (\G matches where each search began, so only touching matches are found)
        assert_eq!(all(r"\G\d", "123a45"), vec!["1", "2", "3"]);
    }

    #[test]
    fn alternation() {
        assert_eq!(all("cat|dog|bird", "dog cat bird cow"), vec!["dog", "cat", "bird"]);
        assert_eq!(first("a|ab", "ab"), Some("a".into()));
        assert_eq!(first("(a|ab)c", "abc"), Some("abc".into()));
        // (The empty alternative wins before b is tried, as in .NET)
        assert_eq!(all("a||b", "ab"), vec!["a", "", ""]);
    }

    #[test]
    fn quantifiers() {
        assert_eq!(first("a*", "aaab"), Some("aaa".into()));
        assert_eq!(first("a+", "baaa"), Some("aaa".into()));
        assert_eq!(first("colou?r", "color"), Some("color".into()));
        assert_eq!(first(r"\d{3}", "12345"), Some("123".into()));
        assert_eq!(first(r"\d{2,}", "1 12345"), Some("12345".into()));
        assert_eq!(first(r"\d{2,3}", "12345"), Some("123".into()));
        assert_eq!(first("a{0}b", "ab"), Some("b".into()));
        assert_eq!(first("x{,2}", "x{,2}"), Some("x{,2}".into()));
        assert_eq!(first("a{", "a{"), Some("a{".into()));
        assert!(error("*a").contains("follows nothing"));
        assert!(error("a**").contains("nested quantifier"));
        assert!(error("a{3,1}").contains("counts down"));
        assert!(error("{2}").contains("follows nothing"));
    }

    #[test]
    fn lazy_quantifiers() {
        assert_eq!(first("<.+?>", "<a><b>"), Some("<a>".into()));
        assert_eq!(first("<.+>", "<a><b>"), Some("<a><b>".into()));
        assert_eq!(first("a*?", "aaa"), Some("".into()));
        assert_eq!(first("a+?", "aaa"), Some("a".into()));
        assert_eq!(first("a??b", "ab"), Some("ab".into()));
        assert_eq!(first(r"\d{2,4}?", "12345"), Some("12".into()));
        assert_eq!(first(r"\d{2,}?", "12345"), Some("12".into()));
    }

    #[test]
    fn empty_loops_end() {
        assert_eq!(first("(a*)*b", "aab"), Some("aab".into()));
        assert_eq!(first("(a?)+", "b"), Some("".into()));
        assert_eq!(group("(a|)*", "aa", 1), Some("".into()));
        assert_eq!(first("(?:)*x", "x"), Some("x".into()));
    }

    #[test]
    fn groups_number_as_dotnet() {
        let r = re(r"(?<year>\d{4})-(\d\d)-(?'day'\d\d)");
        let c = r.captures("on 2024-05-17").unwrap().unwrap();
        assert_eq!(c.get(0).unwrap().as_str(), "2024-05-17");
        // (Unnamed groups first, then named ones in order)
        assert_eq!(c.get(1).unwrap().as_str(), "05");
        assert_eq!(c.get(2).unwrap().as_str(), "2024");
        assert_eq!(c.get(3).unwrap().as_str(), "17");
        assert_eq!(c.name("year").unwrap().as_str(), "2024");
        assert_eq!(c.name("day").unwrap().as_str(), "17");
        assert_eq!(c.name("1").unwrap().as_str(), "05");
        assert_eq!(c.len(), 4);
        assert_eq!(r.captures_len(), 4);
        assert_eq!(r.capture_names().collect::<Vec<_>>(), vec![None, None, Some("year"), Some("day")]);
        assert_eq!(c.get(0).unwrap().start(), 3);
        assert_eq!(c.get(0).unwrap().end(), 13);
    }

    #[test]
    fn noncapturing_and_unmatched_groups() {
        let r = re("(?:a)(b)?(c)");
        let c = r.captures("ac").unwrap().unwrap();
        assert_eq!(r.captures_len(), 3);
        assert!(c.get(1).is_none());
        assert_eq!(c.get(2).unwrap().as_str(), "c");
        assert_eq!(c.iter().map(|m| m.map(|m| m.as_str())).collect::<Vec<_>>(), vec![Some("ac"), None, Some("c")]);
        // (A group in a loop keeps its last pass)
        assert_eq!(group(r"(\w)+", "abc", 1), Some("c".into()));
        // (Explicit capture: plain groups don't capture)
        assert_eq!(re("(?n)(a)(?<b>b)").captures_len(), 2);
    }

    #[test]
    fn explicit_group_numbers() {
        let c = re(r"(?<2>a)(b)").captures("ab").unwrap().unwrap();
        assert_eq!(c.get(1).unwrap().as_str(), "b");
        assert_eq!(c.get(2).unwrap().as_str(), "a");
        assert!(error("(?<0>a)").contains("whole match"));
        assert!(error("(?<1x>a)").contains("can't start with a digit"));
        assert!(error("(?<a-b>x)").contains("balancing"));
    }

    #[test]
    fn backreferences() {
        // (.NET's documented example: doubled words)
        let text = "This this is a nice day. What about this? This tastes good. I saw a a dog.";
        assert_eq!(all(r"(?i)\b(\w+)\s\1\b", text), vec!["This this", "a a"]);
        assert_eq!(all(r"\b(\w+)\s\1\b", text), vec!["a a"]);
        let r = re(r"(?<duplicateWord>\w+)\s\k<duplicateWord>\W(?<nextWord>\w+)");
        let c = r.captures("He said that that was the the correct answer.").unwrap().unwrap();
        assert_eq!(c.name("duplicateWord").unwrap().as_str(), "that");
        assert_eq!(c.name("nextWord").unwrap().as_str(), "was");
        assert!(is(r"(?'q'['])\w+\k'q'", "'hi'"));
        assert!(is(r"(a)\k<1>", "aa"));
        // (A reference to a group that didn't match fails)
        assert!(!is(r"(a)?b\1", "b"));
        assert!(error(r"(a)\2").contains("no group 2"));
        assert!(error(r"\k<nope>").contains("no group named"));
    }

    #[test]
    fn lookahead() {
        // (.NET's documented example)
        assert_eq!(all(r"\b\w+(?=\sis\b)", "The dog is a Malamute."), vec!["dog"]);
        assert_eq!(all(r"\b(?!un)\w+\b", "unite one unethical ethics use untie ultimate"), vec!["one", "ethics", "use", "ultimate"]);
        assert_eq!(group(r"(?=(\d+))\d", "123", 1), Some("123".into()));
        assert_eq!(first(r"\d+(?!\.)", "12.5 7"), Some("1".into()));
    }

    #[test]
    fn lookbehind() {
        // (.NET's documented examples)
        assert_eq!(all(r"(?<=\b20)\d{2}\b", "2010 1999 1861 2140 2009"), vec!["10", "09"]);
        assert_eq!(all(r"\b(?<!un)\w+ly\b", "unlikely friendly unfairly early"), vec!["unlikely", "friendly", "unfairly", "early"]);
        assert_eq!(all(r"(?<!un)\b\w+ly\b", "unlikely friendly"), vec!["unlikely", "friendly"]);
        assert_eq!(all(r"(?<!\$)\b\d+", "$12 34"), vec!["34"]);
        let dates = "Monday February 1, 2010\nWednesday February 3, 2010\nSaturday February 6, 2010\nSunday February 7, 2010\nMonday, February 8, 2010";
        assert_eq!(all(r"(?<!(Saturday|Sunday) )\b\w+ \d{1,2}, \d{4}\b", dates), vec!["February 1, 2010", "February 3, 2010", "February 8, 2010"]);
    }

    #[test]
    fn variable_length_lookbehind() {
        assert_eq!(all(r"(?<=a\w*)c", "abbbc xc ac"), vec!["c", "c"]);
        assert_eq!(all(r"(?<=^|,)\s*\w+", "a, b,c"), vec!["a", " b", "c"]);
        assert_eq!(all(r"(?<!foo.*)bar", "bar foo bar"), vec!["bar"]);
        assert_eq!(re(r"(?<!foo.*)bar").find("bar foo bar").unwrap().unwrap().start(), 0);
        assert_eq!(all(r"(?<=(?:ab|c)+)x", "ababx cx dx"), vec!["x", "x"]);
        // (Groups in a lookbehind capture, and backreferences in one read right to left)
        assert_eq!(group(r"(?<=(a)b)c", "abc", 1), Some("a".into()));
        assert_eq!(group(r"(?<=(\w+) )x", "one two x", 1), Some("two".into()));
        // (Read right to left, a reference in a lookbehind comes before its group, as in .NET)
        assert!(is(r"(?<=\1(\w))x", "aax"));
        assert!(!is(r"(?<=\1(\w))x", "abx"));
        assert!(!is(r"(?<=(\w)\1)x", "aax"));
    }

    #[test]
    fn atomic_groups() {
        // (.NET's documented example: the atomic group can't give back a char for the . after it)
        let backtracking = re(r"(\w)\1+.\b");
        let atomic = re(r"(?>(\w)\1+).\b");
        for (text, both) in [("cccd.", true), ("aaad", true), ("aaaa", false)] {
            assert!(backtracking.is_match(text).unwrap());
            assert_eq!(atomic.is_match(text).unwrap(), both, "{text}");
        }
        assert!(!is("(?>a+)ab", "aaab"));
        assert!(is("(?>a+)b", "aaab"));
        assert_eq!(group("(?>(a+))b", "aab", 1), Some("aa".into()));
    }

    #[test]
    fn ignore_case() {
        assert!(is("(?i)hello", "HeLLo"));
        assert!(!is("hello", "HeLLo"));
        assert!(is("(?i)[a-z]+$", "ABC"));
        assert!(!is("(?i)[^a-z]", "ABC"));
        assert!(is("(?i)ÉTÉ", "été"));
        assert!(is("(?i)σ", "Σ"));
        assert!(is(r"(?i)(ab)\1", "abAB"));
        assert_eq!(all("a(?i)b|c", "aB C c"), vec!["aB", "C", "c"]);
        assert_eq!(all("(?i:a)b", "Ab AB"), vec!["Ab"]);
        assert_eq!(all("(?i)a(?-i)b", "Ab AB"), vec!["Ab"]);
        assert_eq!(all("(?i)a(?-i:b)c", "AbC ABC"), vec!["AbC"]);
    }

    #[test]
    fn pattern_whitespace_option() {
        assert!(is("(?x) a b c  # letters\n d", "abcd"));
        assert!(is("(?x)a [ ]b", "a b"));
        assert!(is(r"(?x)a\ b", "a b"));
        assert!(is("(?x)a +", "aaa"));
        assert!(is("(?ms)^a.b$", "x\na\nb"));
        assert!(is("a(?#a comment)b", "ab"));
    }

    #[test]
    fn option_errors() {
        assert!(error("(?q)").contains("isn't a group or option"));
        assert!(error("(?(a)b|c)").contains("conditional"));
        assert!(error("(a").contains("isn't closed"));
        assert!(error("a)").contains("too many )'s"));
    }

    #[test]
    fn empty_matches_step_on() {
        assert_eq!(re("a*").find_iter("baaa").map(|m| m.unwrap().range()).collect::<Vec<_>>(), vec![0..0, 1..4, 4..4]);
        // (As .NET: an empty match may follow a match right where it ended)
        assert_eq!(replace("a*", "aab", "X"), "XXbX");
        assert_eq!(all("", "é"), vec!["", ""]);
    }

    #[test]
    fn replacements_read_dotnet_syntax() {
        // (.NET's documented example: swapping words)
        assert_eq!(replace(r"(\w+)(\s)(\w+)", "one two", "$3$2$1"), "two one");
        assert_eq!(replace(r"(?<first>\w+) (?<last>\w+)", "Ada Lovelace", "${last}, ${first}"), "Lovelace, Ada");
        assert_eq!(replace(r"\d+", "a1b22", "<$&>"), "a<1>b<22>");
        assert_eq!(replace(r"\d", "ab1cd", "[$`]"), "ab[ab]cd");
        assert_eq!(replace(r"\d", "ab1cd", "[$']"), "ab[cd]cd");
        assert_eq!(replace(r"\d", "ab1cd", "[$_]"), "ab[ab1cd]cd");
        assert_eq!(replace(r"(a)(b)?", "a", "[$+]"), "[]");
        assert_eq!(replace(r"(a)(b)", "ab", "$+"), "b");
        assert_eq!(replace(r"x", "x", "$$1"), "$1");
        assert_eq!(replace(r"(x)", "x", "$1y"), "xy");
        assert_eq!(replace(r"(x)", "x", "${1}0"), "x0");
        // (A number or name that isn't a group, or a lone $, is literal)
        assert_eq!(replace(r"(x)", "x", "$12"), "$12");
        assert_eq!(replace(r"(x)", "x", "${nope}"), "${nope}");
        assert_eq!(replace(r"(x)", "x", "a$"), "a$");
        assert_eq!(replace(r"(x)", "x", "$z"), "$z");
        assert_eq!(replace(r"(a)?b", "b", "[$1]"), "[]");
        assert_eq!(re("o").replacen("foo boo", 2, "0").unwrap(), "f00 boo");
        assert_eq!(re("o").replacen("foo boo", 0, "0").unwrap(), "f00 b00");
    }

    #[test]
    fn splits_as_dotnet() {
        assert_eq!(re("-").split("a-b-c").unwrap(), vec!["a", "b", "c"]);
        assert_eq!(re("(-)").split("plum-pear").unwrap(), vec!["plum", "-", "pear"]);
        assert_eq!(re(",").split("a,").unwrap(), vec!["a", ""]);
        assert_eq!(re("x").split("abc").unwrap(), vec!["abc"]);
    }

    #[test]
    fn escape_as_dotnet() {
        assert_eq!(escape("a.b*c (d) [e] {f} $^|?+#\\"), r"a\.b\*c\ \(d\)\ \[e]\ \{f}\ \$\^\|\?\+\#\\");
        assert_eq!(escape("\t\n\r\x0C"), r"\t\n\r\f");
        for text in ["a.b*c (d) [e] {f} $^|?+#\\", "tab\there", "x\ny", "#x"] {
            assert_eq!(re(&format!("^{}$", escape(text))).find(text).unwrap().unwrap().as_str(), text);
            assert!(re(&format!("(?x)^{}$", escape(text))).is_match(text).unwrap(), "{text}");
        }
    }

    #[test]
    fn byte_offsets_with_wide_chars() {
        let m = re("b+").find("ééébb").unwrap().unwrap();
        assert_eq!((m.start(), m.end(), m.as_str()), (6, 8, "bb"));
        let c = re("(é)(x)").captures("aéx").unwrap().unwrap();
        assert_eq!(c.get(2).unwrap().start(), 3);
    }

    #[test]
    fn runaway_backtracking_stops_with_an_error() {
        let r = re("(a+)+$");
        let text = format!("{}b", "a".repeat(40));
        let e = r.is_match(&text).unwrap_err();
        assert!(e.to_string().contains("took over"), "{e}");
        assert!(e.to_string().contains("(a+)+$"), "{e}");
        assert!(r.replace_all(&text, "x").is_err());
        assert!(r.split(&text).is_err());
        let mut iter = r.captures_iter(&text);
        assert!(iter.next().unwrap().is_err());
        assert!(iter.next().is_none());
        // (A linear pattern over a long text stays well inside the budget)
        let long = "word ".repeat(100_000);
        assert_eq!(re(r"\w+\s").find_iter(&long).count(), 100_000);
    }

    #[test]
    fn deep_or_large_patterns_are_refused() {
        assert!(error(&"(".repeat(200)).contains("nest deeper"));
        assert!(is(&format!("{}a{}", "(".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH)), "a"));
        assert!(error("((a{1000}){1000}){1000}").contains("too large"));
        assert!(error(r"a{99999999999}").contains("too large"));
    }

    #[test]
    fn clones_share_one_program() {
        let r = re("a(b)");
        let copy = r.clone();
        assert_eq!(copy.as_str(), "a(b)");
        assert_eq!(copy.captures("ab").unwrap().unwrap().get(1).unwrap().as_str(), "b");
        assert_eq!(format!("{r:?}"), "Regex(\"a(b)\")");
    }

    #[test]
    fn deep_class_subtractions_are_refused() {
        let deep = format!("[a{}]", "-[a".repeat(100_000));
        assert!(error(&deep).contains("nest deeper"));
        assert!(is(&format!("[a{}]{}", "-[b".repeat(MAX_DEPTH - 1), "]".repeat(MAX_DEPTH - 1)), "a"));
    }

    #[test]
    fn empty_bodies_with_huge_counts_compile_at_once() {
        let r = re("(?:(?:){4000000000}){4000000000}x");
        assert_eq!(r.find("ax").unwrap().unwrap().as_str(), "x");
        assert_eq!(first("a(?:){0,4000000000}b", "ab"), Some("ab".into()));
    }

    #[test]
    fn every_search_of_a_text_shares_one_budget() {
        // (Each b is found after (a+)+c fails on its run of a's, inside one search's budget, so only a budget shared
        // by the whole iteration stops it)
        let text = format!("{}b", "a".repeat(16)).repeat(200);
        let r = re("(a+)+c|b");
        assert!(r.find(&text).unwrap().is_some());
        assert!(r.find_iter(&text).any(|m| m.is_err()));
        assert!(r.replace_all(&text, "x").is_err());
    }

    #[test]
    fn a_search_start_inside_a_char_is_an_error() {
        assert!(re("a").captures_at("éa", 1).is_err());
        assert!(re("a").captures_at("a", 2).is_err());
        assert_eq!(re("a").captures_at("éa", 2).unwrap().unwrap().get(0).unwrap().start(), 2);
    }

    /// A pattern that can't be read is said as .NET's Regex says it, for a translated script's errors.
    #[test]
    fn errors_are_said_as_dotnet_says_them() {
        let message = |p: &str| Regex::new(p).err().map(|e| e.dotnet_message(p)).unwrap_or_default();
        assert_eq!(message("("), "Invalid pattern '(' at offset 1. Not enough )'s.");
        assert_eq!(message("a)"), "Invalid pattern 'a)' at offset 2. Too many )'s.");
        assert_eq!(message("[a"), "Invalid pattern '[a' at offset 2. Unterminated [] set.");
        assert_eq!(message("a\\"), "Invalid pattern 'a\\' at offset 2. Illegal \\ at end of pattern.");
    }

}
