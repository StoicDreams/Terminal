//! PowerShell's text as tokens, read as PowerShell's own tokenizer reads it: the parser asks for each token in
//! expression mode (operators, numbers, members: `$a -eq 1`) or command mode (bare words and parameters: a
//! command's arguments), since the same characters mean different things in each.
//!
//! Text in double quotes and bare words keep their `$name` parts as variables and their `$(...)` parts as the
//! range of text between the parentheses, which the parser reads as statements.

use super::powershell::{PsError, Var};

type R<T> = Result<T, PsError>;

/// How deep blocks, values and `$(...)` in text may nest: deeper is refused, as no script needs it and hostile text
/// nested thousands deep overflowed the stack (and read `$(` in text again for each level it was inside).
pub const MOST_NESTED: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Operators (`-eq`, `+`), numbers and type names, as after `=` or inside `( )`
    Expression,
    /// Bare words and parameters (`-Name`, `-Name:value`), as in a command's arguments
    Command,
}

/// A part of text in double quotes or of a bare word.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    Var(Var),
    /// `$(...)`: the statements from `start` up to `end`, its closing parenthesis
    Sub { start: usize, end: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    End,
    NewLine,
    Semi,
    Pipe,
    AndAnd,
    OrOr,
    /// `&`: the call operator
    Amp,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    AtParen,
    AtBrace,
    DollarParen,
    ColonColon,
    DotDot,
    Dot,
    /// `?.`
    QDot,
    Comma,
    Variable(Var),
    /// `@name`
    Splat(String),
    /// Text in quotes, here-strings too: `expandable` in double quotes
    Str { parts: Vec<Part>, expandable: bool },
    /// A number as written (`10`, `0x1F`, `1.5e3`, `2GB`, `10L`), read by `powershell::number`
    Number(String),
    /// `-eq`, `-and`, `-f`, `-not` and the rest, lowercase without the dash
    Op(String),
    /// `+ - * / % ! = == += -= *= /= %= ++ -- ?? ??= ? :`
    Sym(&'static str),
    /// `-Name`, or `-Name:` when a value follows the colon (in expression mode, a `-word` that isn't an operator)
    Parameter { name: String, colon: bool },
    /// A `-name` joined to more text (`-name=value`): a word, not a parameter
    ParamWord(Vec<Part>),
    /// A bare word: a command's name or argument (`./build.ps1`, `*.js`, `$dir/out`)
    Word(Vec<Part>),
    /// `>`, `>>`, `2>`, `2>&1`, `*>` and the rest
    Redirect(&'static str),
    Unknown(char),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: Tok,
    pub start: usize,
    pub end: usize,
    /// Whether spaces, a comment or a continued line come before it
    pub space_before: bool,
}

/// Redirections that send one stream to another, taking no file.
pub const MERGES: &[&str] = &["2>&1", "*>&1", "3>&1", "4>&1", "5>&1", "6>&1", "1>&2"];
const TO_FILES: &[&str] = &["*>>", "*>", "1>>", "1>", "2>>", "2>", "3>>", "3>", "4>>", "4>", "5>>", "5>", "6>>", "6>", ">>", ">"];

/// The operators written as `-name`, any of them.
const DASH_OPS: &[&str] = &[
    "eq", "ne", "gt", "ge", "lt", "le", "like", "notlike", "match", "notmatch", "contains", "notcontains", "in", "notin",
    "replace", "split", "join", "is", "isnot", "as", "ieq", "ine", "igt", "ige", "ilt", "ile", "ilike", "inotlike",
    "imatch", "inotmatch", "ireplace", "isplit", "icontains", "inotcontains", "iin", "inotin", "ceq", "cne", "cgt",
    "cge", "clt", "cle", "clike", "cnotlike", "cmatch", "cnotmatch", "creplace", "csplit", "ccontains", "cnotcontains",
    "cin", "cnotin", "band", "bor", "bxor", "bnot", "shl", "shr", "and", "or", "xor", "not", "f",
];

fn ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn double_quote(c: char) -> bool {
    super::PS_DOUBLE_QUOTES.contains(&c)
}

fn single_quote(c: char) -> bool {
    super::PS_SINGLE_QUOTES.contains(&c)
}

/// A backtick escape's character.
pub fn escape(c: char) -> char {
    match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '0' => '\0',
        'a' => '\u{7}',
        'b' => '\u{8}',
        'e' => '\u{1b}',
        'f' => '\u{c}',
        'v' => '\u{b}',
        other => other,
    }
}

/// A variable's name with its scope or drive (`env:PATH`, `global:x`) split off.
pub fn split_scope(name: &str) -> Var {
    match name.split_once(':') {
        Some((scope, rest)) => Var { name: rest.to_string(), scope: Some(scope.to_lowercase()) },
        None => Var { name: name.to_string(), scope: None },
    }
}

/// Where each line ends, for the lines tokens are on.
pub fn newlines(c: &[char]) -> Vec<usize> {
    c.iter().enumerate().filter(|(_, c)| **c == '\n').map(|(i, _)| i).collect()
}

/// The comments read, by where each starts: its line and its text (without `#`, or `<#` and `#>`).
pub type Comments = std::cell::RefCell<std::collections::BTreeMap<usize, (usize, String)>>;

#[derive(Debug, Clone, Copy)]
pub struct Lexer<'a> {
    c: &'a [char],
    newlines: &'a [usize],
    /// Where the text read ends (a `$(...)`'s closing parenthesis, when reading one)
    limit: usize,
    /// Where the comments passed over are kept, when the parser wants them (to carry them to a translation)
    comments: Option<&'a Comments>,
    /// How many `$(...)` in text the text read is inside
    depth: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(c: &'a [char], newlines: &'a [usize]) -> Self {
        Lexer { c, newlines, limit: c.len(), comments: None, depth: 0 }
    }

    /// The same lexer, keeping the comments it passes over in `comments`.
    pub fn keeping_comments(self, comments: &'a Comments) -> Self {
        Lexer { comments: Some(comments), ..self }
    }

    /// The comments kept that start before `pos`, taken in order: their lines and texts.
    pub fn take_comments_before(&self, pos: usize) -> Vec<(usize, String)> {
        let Some(comments) = self.comments else { return Vec::new() };
        let mut kept = comments.borrow_mut();
        let rest = kept.split_off(&pos);
        let before = std::mem::replace(&mut *kept, rest);
        before.into_values().collect()
    }

    /// Keeps a comment from `start` to `end` (its markers included), once however often it's passed over.
    fn keep_comment(&self, start: usize, end: usize, block: bool) {
        let Some(comments) = self.comments else { return };
        // (Only a comment starting a line or after a space: `a#b` is a word)
        if start > 0 && !self.c[start - 1].is_whitespace() {
            return;
        }
        let (from, to) = if block { (start + 2, end.saturating_sub(2).max(start + 2)) } else { (start + 1, end) };
        let text: String = self.c[from.min(to)..to].iter().collect();
        comments.borrow_mut().entry(start).or_insert_with(|| (self.line(start), text));
    }

    /// The same text, read only up to `limit`.
    pub fn bounded(self, limit: usize) -> Self {
        Lexer { limit: limit.min(self.c.len()), ..self }
    }

    /// Where reading starts: after a byte order mark.
    pub fn start(&self) -> usize {
        usize::from(self.c.first() == Some(&'\u{feff}'))
    }

    pub fn line(&self, pos: usize) -> usize {
        self.newlines.partition_point(|&n| n < pos) + 1
    }

    pub fn text(&self, start: usize, end: usize) -> String {
        self.c[start.min(self.limit)..end.min(self.limit)].iter().collect()
    }

    /// A token's first character, to name it in a message.
    pub fn first_char(&self, token: &Token) -> char {
        self.c.get(token.start).copied().unwrap_or(' ')
    }

    /// `` `u{1F600} ``: a character by its code (the backtick already read), and where its text ends.
    fn code_escape(&self, at: usize) -> Option<(char, usize)> {
        if self.at(at) != Some('u') || self.at(at + 1) != Some('{') {
            return None;
        }
        let mut close = at + 2;
        while self.at(close).is_some_and(|c| c.is_ascii_hexdigit()) {
            close += 1;
        }
        let digits: String = (at + 2..close).filter_map(|i| self.at(i)).collect();
        let c = u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32)?;
        (self.at(close) == Some('}')).then_some((c, close + 1))
    }

    pub fn at(&self, i: usize) -> Option<char> {
        if i < self.limit { self.c.get(i).copied() } else { None }
    }

    fn starts(&self, i: usize, text: &str) -> bool {
        text.chars().enumerate().all(|(n, c)| self.at(i + n) == Some(c))
    }

    fn fail<T>(&self, pos: usize, message: impl Into<String>) -> R<T> {
        Err(PsError { line: self.line(pos), message: message.into() })
    }

    /// Past spaces, comments and lines continued with a backtick. In command mode `#` starts a comment only after
    /// a space (`a#b` is a word, as PowerShell reads it).
    pub fn skip(&self, mut p: usize, mode: Mode) -> usize {
        loop {
            match self.at(p) {
                Some('\n') | None => return p,
                Some('`') if self.at(p + 1) == Some('\n') => p += 2,
                Some('`') if self.at(p + 1) == Some('\r') && self.at(p + 2) == Some('\n') => p += 3,
                Some('<') if self.at(p + 1) == Some('#') => {
                    let start = p;
                    while p < self.limit && !self.starts(p, "#>") {
                        p += 1;
                    }
                    p = (p + 2).min(self.limit);
                    self.keep_comment(start, p, true);
                }
                Some('#') if mode == Mode::Expression || p == 0 || self.c[p - 1].is_whitespace() => {
                    let start = p;
                    while self.at(p).is_some_and(|c| c != '\n') {
                        p += 1;
                    }
                    self.keep_comment(start, p, false);
                }
                Some(c) if c.is_whitespace() => p += 1,
                _ => return p,
            }
        }
    }

    /// The token at `pos` (after any spaces and comments), read in `mode`.
    pub fn next(&self, pos: usize, mode: Mode) -> R<Token> {
        let start = self.skip(pos, mode);
        let (kind, end) = self.token(start, mode)?;
        Ok(Token { kind, start, end, space_before: start > pos })
    }

    fn token(&self, p: usize, mode: Mode) -> R<(Tok, usize)> {
        let Some(c) = self.at(p) else { return Ok((Tok::End, p)) };
        let next = self.at(p + 1);
        let one = |t: Tok| Ok((t, p + 1));
        match c {
            '\n' => one(Tok::NewLine),
            ';' => one(Tok::Semi),
            '|' if next == Some('|') => Ok((Tok::OrOr, p + 2)),
            '|' => one(Tok::Pipe),
            '&' if next == Some('&') => Ok((Tok::AndAnd, p + 2)),
            '&' => one(Tok::Amp),
            '(' => one(Tok::LParen),
            ')' => one(Tok::RParen),
            '{' => one(Tok::LBrace),
            '}' => one(Tok::RBrace),
            ',' => one(Tok::Comma),
            '$' => self.dollar(p),
            '@' => self.at_sign(p),
            c if single_quote(c) || double_quote(c) => self.string(p),
            _ => {
                if let Some(op) = self.redirect(p) {
                    return Ok((Tok::Redirect(op), p + op.len()));
                }
                if c == '<' {
                    return one(Tok::Unknown('<'));
                }
                match mode {
                    Mode::Expression => self.expression_token(p, c),
                    Mode::Command => self.command_token(p, c),
                }
            }
        }
    }

    fn redirect(&self, p: usize) -> Option<&'static str> {
        if !self.at(p).is_some_and(|c| c.is_ascii_digit() || c == '*' || c == '>') {
            return None;
        }
        MERGES.iter().chain(TO_FILES).copied().find(|op| self.starts(p, op))
    }

    fn expression_token(&self, p: usize, c: char) -> R<(Tok, usize)> {
        let next = self.at(p + 1);
        let sym = |s: &'static str| Ok((Tok::Sym(s), p + s.len()));
        match c {
            '[' => Ok((Tok::LBracket, p + 1)),
            ']' => Ok((Tok::RBracket, p + 1)),
            c if c.is_ascii_digit() => Ok(self.number(p)),
            '.' if next == Some('.') => Ok((Tok::DotDot, p + 2)),
            '.' if next.is_some_and(|c| c.is_ascii_digit()) => Ok(self.number(p)),
            '.' => Ok((Tok::Dot, p + 1)),
            '-' => Ok(self.dash(p)),
            '+' if next == Some('+') => sym("++"),
            '+' if next == Some('=') => sym("+="),
            '+' => sym("+"),
            '*' if next == Some('=') => sym("*="),
            '*' => sym("*"),
            '/' if next == Some('=') => sym("/="),
            '/' => sym("/"),
            '%' if next == Some('=') => sym("%="),
            '%' => sym("%"),
            '!' => sym("!"),
            '=' if next == Some('=') => sym("=="),
            '=' => sym("="),
            '?' if self.starts(p, "??=") => sym("??="),
            '?' if next == Some('?') => sym("??"),
            '?' if next == Some('.') => Ok((Tok::QDot, p + 2)),
            // (A ternary's `?` has a space after it; `?` in a word is part of it)
            '?' if next.is_some_and(char::is_whitespace) => sym("?"),
            ':' if next == Some(':') => Ok((Tok::ColonColon, p + 2)),
            ':' => sym(":"),
            c if c.is_alphabetic() || c == '_' => {
                let end = self.bare_end(p);
                Ok((Tok::Word(vec![Part::Text(self.text(p, end))]), end))
            }
            c => Ok((Tok::Unknown(c), p + 1)),
        }
    }

    fn command_token(&self, p: usize, c: char) -> R<(Tok, usize)> {
        match c {
            '[' if self.cast_ahead(p) => Ok((Tok::LBracket, p + 1)),
            '-' if self.at(p + 1).is_some_and(|c| c.is_alphabetic() || c == '_' || c == '?') => self.parameter(p),
            _ => {
                let (parts, end) = self.word_parts(p)?;
                Ok((Tok::Word(parts), end))
            }
        }
    }

    /// A word as an expression reads one (a keyword, a switch case, a function's name): up to a space or a
    /// bracket.
    fn bare_end(&self, mut p: usize) -> usize {
        while let Some(c) = self.at(p) {
            if c.is_whitespace() || ";|(){}]\"'<>,".contains(c) || c == '&' && self.at(p + 1) == Some('&') {
                break;
            }
            p += 1;
        }
        p
    }

    /// A number: digits and letters (hexadecimal, a type letter, KB to PB), a fraction and an exponent.
    fn number(&self, start: usize) -> (Tok, usize) {
        let mut p = start;
        while let Some(d) = self.at(p) {
            let fraction = d == '.' && self.at(p + 1).is_some_and(|n| n.is_ascii_digit());
            let exponent = (d == '+' || d == '-') && p > start && matches!(self.c[p - 1], 'e' | 'E') && !self.c[start..p].contains(&'x');
            if d.is_ascii_alphanumeric() || fraction || exponent {
                p += 1;
            } else {
                break;
            }
        }
        (Tok::Number(self.text(start, p)), p)
    }

    /// `-` in expression mode: `--`, `-=`, an operator (`-eq`), another `-word`, or a minus.
    fn dash(&self, p: usize) -> (Tok, usize) {
        match self.at(p + 1) {
            Some('-') => (Tok::Sym("--"), p + 2),
            Some('=') => (Tok::Sym("-="), p + 2),
            Some(c) if c.is_alphabetic() => {
                let mut end = p + 1;
                while self.at(end).is_some_and(char::is_alphabetic) {
                    end += 1;
                }
                let word = self.text(p + 1, end).to_lowercase();
                if DASH_OPS.contains(&word.as_str()) && !self.at(end).is_some_and(ident) {
                    return (Tok::Op(word), end);
                }
                while self.at(end).is_some_and(ident) {
                    end += 1;
                }
                (Tok::Parameter { name: self.text(p + 1, end), colon: false }, end)
            }
            _ => (Tok::Sym("-"), p + 1),
        }
    }

    /// `-Name` or `-Name:` in command mode, or a word when more text is joined on (`-name=value`).
    fn parameter(&self, p: usize) -> R<(Tok, usize)> {
        let mut e = p + 1;
        while self.at(e).is_some_and(|c| ident(c) || c == '-' || c == '?') {
            e += 1;
        }
        let name = self.text(p + 1, e);
        match self.at(e) {
            Some(':') if !matches!(self.at(e + 1), Some('/' | '\\')) => Ok((Tok::Parameter { name, colon: true }, e + 1)),
            None => Ok((Tok::Parameter { name, colon: false }, e)),
            Some(c) if c.is_whitespace() || ";|)}({<>".contains(c) => Ok((Tok::Parameter { name, colon: false }, e)),
            Some('&') if self.at(e + 1) == Some('&') => Ok((Tok::Parameter { name, colon: false }, e)),
            _ => {
                let (parts, end) = self.word_parts(p)?;
                Ok((Tok::ParamWord(parts), end))
            }
        }
    }

    /// Whether `[` in command mode starts a cast such as `[int]$x` rather than a word.
    fn cast_ahead(&self, p: usize) -> bool {
        let mut i = p + 1;
        while self.at(i).is_some_and(|c| ident(c) || c == '.' || c == '[') {
            i += 1;
        }
        self.at(i) == Some(']') && self.at(i + 1).is_some_and(|c| c == '$' || c == '(' || c == ':')
    }

    /// A bare word from `p`: text, with backtick escapes, quoted parts and `$name` parts, up to a space or a
    /// bracket (a parenthesis or brace after a word starts the next argument, as in PowerShell).
    pub fn word_parts(&self, p: usize) -> R<(Vec<Part>, usize)> {
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut q = p;
        while let Some(c) = self.at(q) {
            if c.is_whitespace() || ";|)},<>({".contains(c) || c == '&' && self.at(q + 1) == Some('&') {
                break;
            }
            match c {
                '`' => {
                    q += 1;
                    if let Some((c, after)) = self.code_escape(q) {
                        text.push(c);
                        q = after;
                    } else if let Some(e) = self.at(q) {
                        text.push(escape(e));
                        q += 1;
                    }
                }
                // (Any of PowerShell's quotes starts quoted text in a word, the typographic ones too)
                c if single_quote(c) || double_quote(c) => {
                    if !text.is_empty() {
                        parts.push(Part::Text(std::mem::take(&mut text)));
                    }
                    let (inner, _, end) = self.string_parts(q)?;
                    parts.extend(inner);
                    q = end;
                }
                '$' => {
                    if !text.is_empty() {
                        parts.push(Part::Text(std::mem::take(&mut text)));
                    }
                    let (part, end) = self.dollar_part(q)?;
                    parts.push(part);
                    q = end;
                }
                _ => {
                    text.push(c);
                    q += 1;
                }
            }
        }
        if !text.is_empty() || parts.is_empty() {
            parts.push(Part::Text(text));
        }
        Ok((parts, q))
    }

    /// `$` and what follows: `$(`, a variable, or `$` alone.
    fn dollar(&self, p: usize) -> R<(Tok, usize)> {
        match self.at(p + 1) {
            Some('(') => Ok((Tok::DollarParen, p + 2)),
            Some('{') => {
                let mut end = p + 2;
                while self.at(end).is_some_and(|c| c != '}') {
                    end += 1;
                }
                if self.at(end).is_none() {
                    return self.fail(end, "needs '}'");
                }
                Ok((Tok::Variable(split_scope(&self.text(p + 2, end))), end + 1))
            }
            Some(c @ ('?' | '$' | '^')) => Ok((Tok::Variable(Var { name: c.to_string(), scope: None }), p + 2)),
            Some(c) if ident(c) => {
                // (`?` is part of a variable's name: `$port?` is the variable port?, as PowerShell reads it)
                let named = |c: char| ident(c) || c == '?';
                let mut end = p + 1;
                while self.at(end).is_some_and(named) {
                    end += 1;
                }
                // (A scope or drive: $env:PATH, $global:x)
                if self.at(end) == Some(':') && self.at(end + 1).is_some_and(named) {
                    end += 1;
                    while self.at(end).is_some_and(named) {
                        end += 1;
                    }
                }
                Ok((Tok::Variable(split_scope(&self.text(p + 1, end))), end))
            }
            _ => Ok((Tok::Unknown('$'), p + 1)),
        }
    }

    /// A `$` part of text: a variable, `$(...)` with its range, or a `$` that is only itself.
    fn dollar_part(&self, p: usize) -> R<(Part, usize)> {
        if self.at(p + 1) == Some('(') {
            let end = self.sub_end(p + 2)?;
            return Ok((Part::Sub { start: p + 2, end }, end + 1));
        }
        match self.dollar(p)? {
            (Tok::Variable(v), end) => Ok((Part::Var(v), end)),
            (_, end) => Ok((Part::Text("$".into()), end)),
        }
    }

    /// The closing parenthesis of `$(` whose statements start at `start`.
    fn sub_end(&self, start: usize) -> R<usize> {
        if self.depth >= MOST_NESTED {
            return self.fail(start, format!("is nested more than {MOST_NESTED} deep"));
        }
        let inner = Lexer { depth: self.depth + 1, ..*self };
        let mut depth = 1;
        let mut q = start;
        loop {
            let t = inner.next(q, Mode::Command)?;
            match t.kind {
                Tok::LParen | Tok::DollarParen | Tok::AtParen => depth += 1,
                Tok::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(t.start);
                    }
                }
                Tok::End => return self.fail(t.start, "needs ')' to close what it opened"),
                _ => {}
            }
            q = t.end;
        }
    }

    fn at_sign(&self, p: usize) -> R<(Tok, usize)> {
        match self.at(p + 1) {
            Some('(') => Ok((Tok::AtParen, p + 2)),
            Some('{') => Ok((Tok::AtBrace, p + 2)),
            Some(c) if single_quote(c) || double_quote(c) => self.string(p),
            _ => {
                let (name, end) = self.ident_run(p + 1);
                Ok((Tok::Splat(name), end))
            }
        }
    }

    /// Text in quotes at `p`, a here-string when `p` is its `@`.
    fn string(&self, p: usize) -> R<(Tok, usize)> {
        let (parts, expandable, end) = self.string_parts(p)?;
        Ok((Tok::Str { parts, expandable }, end))
    }

    /// Text in quotes at `p`: its parts, whether it is in double quotes, and where it ends.
    fn string_parts(&self, p: usize) -> R<(Vec<Part>, bool, usize)> {
        let here = self.at(p) == Some('@');
        let mut q = p + usize::from(here);
        let quote = self.at(q).unwrap_or('"');
        let expandable = double_quote(quote);
        q += 1;
        if here {
            // (The text starts on the next line and ends at a line starting with the quote and @)
            while self.at(q).is_some_and(|c| c != '\n') {
                q += 1;
            }
            let start = q + 1;
            // (Any of PowerShell's quotes of its kind closes it, the typographic ones too, as PowerShell reads them)
            let kind = |c: char| if expandable { double_quote(c) } else { single_quote(c) };
            let closes = |i: usize| self.at(i).is_some_and(kind) && self.at(i + 1) == Some('@');
            let (body_end, after) = if closes(start) {
                // (An empty here-string closes on its first line)
                (start, start + 2)
            } else {
                match (start..self.limit).find(|&i| self.at(i) == Some('\n') && closes(i + 1)) {
                    Some(i) => (i, i + 3),
                    None => return self.fail(start, "has a here-string that isn't closed"),
                }
            };
            let mut body_end = body_end;
            while body_end > start && self.c[body_end - 1] == '\r' {
                body_end -= 1;
            }
            if !expandable {
                return Ok((vec![Part::Text(self.text(start, body_end))], false, after));
            }
            let (parts, _) = self.bounded(body_end).expandable(start, false)?;
            return Ok((parts, true, after));
        }
        if !expandable {
            let mut text = String::new();
            loop {
                match self.at(q) {
                    None => return self.fail(q, "needs a closing ' for its text"),
                    // (Any two of PowerShell's single quotes are one, the second, as PowerShell reads them: `’’` too)
                    Some(c) if single_quote(c) && let Some(second) = self.at(q + 1).filter(|n| single_quote(*n)) => {
                        text.push(second);
                        q += 2;
                    }
                    Some(c) if single_quote(c) => return Ok((vec![Part::Text(text)], false, q + 1)),
                    Some(c) => {
                        text.push(c);
                        q += 1;
                    }
                }
            }
        }
        let (parts, end) = self.expandable(q, true)?;
        Ok((parts, true, end))
    }

    /// The parts of double-quoted text from `p`, up to its closing quote when `closing`, or else the limit.
    fn expandable(&self, mut p: usize, closing: bool) -> R<(Vec<Part>, usize)> {
        let mut parts = Vec::new();
        let mut text = String::new();
        loop {
            let Some(c) = self.at(p) else {
                if closing {
                    return self.fail(p, "needs a closing \" for its text");
                }
                break;
            };
            let close = closing && double_quote(c);
            if close && self.at(p + 1).is_some_and(double_quote) {
                text.push('"');
                p += 2;
                continue;
            }
            if close {
                p += 1;
                break;
            }
            match c {
                '`' => {
                    p += 1;
                    if let Some((c, after)) = self.code_escape(p) {
                        text.push(c);
                        p = after;
                    } else if let Some(e) = self.at(p) {
                        text.push(escape(e));
                        p += 1;
                    }
                }
                '$' => {
                    if !text.is_empty() {
                        parts.push(Part::Text(std::mem::take(&mut text)));
                    }
                    let (part, end) = self.dollar_part(p)?;
                    parts.push(part);
                    p = end;
                }
                c => {
                    text.push(c);
                    p += 1;
                }
            }
        }
        if !text.is_empty() || parts.is_empty() {
            parts.push(Part::Text(text));
        }
        Ok((parts, p))
    }

    /// Letters, digits and `_` from `p`.
    pub fn ident_run(&self, p: usize) -> (String, usize) {
        let mut end = p;
        while self.at(end).is_some_and(ident) {
            end += 1;
        }
        (self.text(p, end), end)
    }

    /// A member's name right after `.` or `?.`: a name, text in quotes, or a variable. None when there's none.
    pub fn member(&self, p: usize) -> R<Option<Token>> {
        let (kind, end) = match self.at(p) {
            Some(c) if ident(c) => {
                let (name, end) = self.ident_run(p);
                (Tok::Word(vec![Part::Text(name)]), end)
            }
            Some(c) if single_quote(c) || double_quote(c) => self.string(p)?,
            Some('$') => self.dollar(p)?,
            _ => return Ok(None),
        };
        Ok(Some(Token { kind, start: p, end, space_before: false }))
    }

    /// A map's key written bare: letters, digits, `_`, `-` and `.`.
    pub fn key(&self, p: usize) -> (String, usize) {
        let mut end = p;
        while self.at(end).is_some_and(|c| ident(c) || c == '-' || c == '.') {
            end += 1;
        }
        (self.text(p, end), end)
    }

    /// A type literal `[name]` at `p`: its name, and where it ends.
    pub fn type_literal(&self, p: usize) -> R<(String, usize)> {
        let start = p + 1;
        let mut q = start;
        let mut depth = 1;
        while let Some(c) = self.at(q) {
            match c {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok((self.text(start, q).trim().to_string(), q + 1));
                    }
                }
                '\n' => return self.fail(q, "has a type that isn't closed"),
                _ => {}
            }
            q += 1;
        }
        self.fail(q, "needs ']'")
    }

    /// An attribute `[Name(...)]` at `p`: its text, and where it ends. None when what's there isn't one.
    pub fn attribute(&self, p: usize) -> Option<(String, usize)> {
        if self.at(p) != Some('[') {
            return None;
        }
        let mut q = p;
        let mut depth = 0;
        let mut has_paren = false;
        while let Some(c) = self.at(q) {
            q += 1;
            match c {
                // (Text in quotes says nothing of where it ends: ValidatePattern('[^\]]'))
                '\'' | '"' if has_paren => {
                    while let Some(inner) = self.at(q) {
                        q += 1;
                        if inner == c {
                            break;
                        }
                        if inner == '`' && c == '"' {
                            q += 1;
                        }
                    }
                }
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                '(' => has_paren = true,
                '\n' if depth == 1 && !has_paren => break,
                _ => {}
            }
        }
        (depth == 0 && has_paren).then(|| (self.text(p, q), q))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every token of `source` read in `mode`, up to its end.
    fn tokens(source: &str, mode: Mode) -> Vec<Tok> {
        let c: Vec<char> = source.chars().collect();
        let lines = newlines(&c);
        let lx = Lexer::new(&c, &lines);
        let mut pos = lx.start();
        let mut found = Vec::new();
        loop {
            let Ok(t) = lx.next(pos, mode) else { panic!("{source}: {:?}", lx.next(pos, mode)) };
            if t.kind == Tok::End {
                return found;
            }
            pos = t.end;
            found.push(t.kind);
        }
    }

    fn text(t: &str) -> Part {
        Part::Text(t.into())
    }

    fn var(name: &str, scope: Option<&str>) -> Var {
        Var { name: name.into(), scope: scope.map(Into::into) }
    }

    fn word(t: &str) -> Tok {
        Tok::Word(vec![text(t)])
    }

    #[test]
    fn variables_with_scopes_braces_and_drives() {
        assert_eq!(
            tokens("$a $global:b ${env:ProgramFiles(x86)} $env:PATH $_ $? $$ $", Mode::Expression),
            vec![
                Tok::Variable(var("a", None)),
                Tok::Variable(var("b", Some("global"))),
                Tok::Variable(var("ProgramFiles(x86)", Some("env"))),
                Tok::Variable(var("PATH", Some("env"))),
                Tok::Variable(var("_", None)),
                Tok::Variable(var("?", None)),
                Tok::Variable(var("$", None)),
                Tok::Unknown('$'),
            ]
        );
    }

    #[test]
    fn strings_of_all_four_kinds_with_escapes() {
        let found = tokens("'it''s' \"a `$b `t$c$(d)\" @'\nraw $x\n'@ @\"\nhi $y\n\"@", Mode::Expression);
        assert_eq!(found[0], Tok::Str { parts: vec![text("it's")], expandable: false });
        // (Curly single quotes doubled are one, as PowerShell reads them: the text went on past them, 2026-12-10)
        assert_eq!(tokens("'a\u{2019}\u{2019}b\u{2018}' c'", Mode::Expression), vec![Tok::Str { parts: vec![text("a\u{2019}b' c")], expandable: false }]);
        let Tok::Str { parts, expandable: true } = &found[1] else { panic!("{found:?}") };
        assert_eq!(parts[0], text("a $b \t"));
        assert_eq!(parts[1], Part::Var(var("c", None)));
        assert!(matches!(parts[2], Part::Sub { start, end } if end == start + 1));
        assert_eq!(found[2], Tok::Str { parts: vec![text("raw $x")], expandable: false });
        assert_eq!(found[3], Tok::Str { parts: vec![text("hi "), Part::Var(var("y", None))], expandable: true });
        assert_eq!(found.len(), 4);
    }

    #[test]
    fn a_sub_expression_in_text_ends_at_its_own_parenthesis() {
        let source = "\"x $(Get-Date -f ')' (1 + (2))) y\"";
        let found = tokens(source, Mode::Expression);
        let Tok::Str { parts, .. } = &found[0] else { panic!("{found:?}") };
        let Part::Sub { start, end } = parts[1] else { panic!("{parts:?}") };
        let c: Vec<char> = source.chars().collect();
        assert_eq!(c[start..end].iter().collect::<String>(), "Get-Date -f ')' (1 + (2))");
        assert_eq!(parts[2], text(" y"));
    }

    #[test]
    fn numbers_with_multipliers_hex_and_type_letters() {
        assert_eq!(
            tokens("10KB 0x1F 10L 2.5d 1e-3 .5 1..3", Mode::Expression),
            vec![
                Tok::Number("10KB".into()),
                Tok::Number("0x1F".into()),
                Tok::Number("10L".into()),
                Tok::Number("2.5d".into()),
                Tok::Number("1e-3".into()),
                Tok::Number(".5".into()),
                Tok::Number("1".into()),
                Tok::DotDot,
                Tok::Number("3".into()),
            ]
        );
    }

    #[test]
    fn operators_in_every_case_form() {
        assert_eq!(
            tokens("-eq -CEQ -ilike -and -not -f -bnot -Foo - -- -= += ++ ?? ??= ! == ? :", Mode::Expression),
            vec![
                Tok::Op("eq".into()),
                Tok::Op("ceq".into()),
                Tok::Op("ilike".into()),
                Tok::Op("and".into()),
                Tok::Op("not".into()),
                Tok::Op("f".into()),
                Tok::Op("bnot".into()),
                Tok::Parameter { name: "Foo".into(), colon: false },
                Tok::Sym("-"),
                Tok::Sym("--"),
                Tok::Sym("-="),
                Tok::Sym("+="),
                Tok::Sym("++"),
                Tok::Sym("??"),
                Tok::Sym("??="),
                Tok::Sym("!"),
                Tok::Sym("=="),
                Tok::Sym("?"),
                Tok::Sym(":"),
            ]
        );
    }

    #[test]
    fn the_same_text_reads_by_mode() {
        assert_eq!(tokens("-eq 5", Mode::Command), vec![Tok::Parameter { name: "eq".into(), colon: false }, word("5")]);
        assert_eq!(tokens("-eq 5", Mode::Expression), vec![Tok::Op("eq".into()), Tok::Number("5".into())]);
        assert_eq!(tokens("*.js", Mode::Command), vec![word("*.js")]);
        assert_eq!(tokens("a.b", Mode::Expression), vec![word("a.b")]);
        assert_eq!(tokens("./x.ps1", Mode::Command), vec![word("./x.ps1")]);
        assert_eq!(tokens("./x", Mode::Expression)[0], Tok::Dot);
    }

    #[test]
    fn parameters_and_words_in_command_mode() {
        assert_eq!(
            tokens("-Path -Depth:2 -a=b --minify -5 -Uri:/x", Mode::Command),
            vec![
                Tok::Parameter { name: "Path".into(), colon: false },
                Tok::Parameter { name: "Depth".into(), colon: true },
                word("2"),
                Tok::ParamWord(vec![text("-a=b")]),
                word("--minify"),
                word("-5"),
                Tok::ParamWord(vec![text("-Uri:/x")]),
            ]
        );
    }

    #[test]
    fn bare_words_keep_their_parts_and_end_at_brackets() {
        assert_eq!(
            tokens("$dir/out a\"b $c\"d `$e System.Text.UTF8Encoding($false) a{b}", Mode::Command),
            vec![
                Tok::Variable(var("dir", None)),
                word("/out"),
                Tok::Word(vec![text("a"), text("b "), Part::Var(var("c", None)), text("d")]),
                word("$e"),
                word("System.Text.UTF8Encoding"),
                Tok::LParen,
                Tok::Variable(var("false", None)),
                Tok::RParen,
                word("a"),
                Tok::LBrace,
                word("b"),
                Tok::RBrace,
            ]
        );
    }

    #[test]
    fn types_and_openers() {
        assert_eq!(
            tokens("[int]$x @(1) @{} $(2) [IO.Path]::Combine @args", Mode::Expression),
            vec![
                Tok::LBracket,
                word("int"),
                Tok::RBracket,
                Tok::Variable(var("x", None)),
                Tok::AtParen,
                Tok::Number("1".into()),
                Tok::RParen,
                Tok::AtBrace,
                Tok::RBrace,
                Tok::DollarParen,
                Tok::Number("2".into()),
                Tok::RParen,
                Tok::LBracket,
                word("IO.Path"),
                Tok::RBracket,
                Tok::ColonColon,
                word("Combine"),
                Tok::Splat("args".into()),
            ]
        );
        let c: Vec<char> = "[System.Collections.Generic.List[string]]$x [Parameter(Mandatory)][int]".chars().collect();
        let lines = newlines(&c);
        let lx = Lexer::new(&c, &lines);
        assert_eq!(lx.type_literal(0).unwrap(), ("System.Collections.Generic.List[string]".into(), 41));
        assert_eq!(lx.attribute(44), Some(("[Parameter(Mandatory)]".into(), 66)));
        assert_eq!(lx.attribute(66), None);
        // (In command mode `[` starts a cast only when a value follows it)
        assert_eq!(tokens("[int]$x [abc]", Mode::Command)[0], Tok::LBracket);
        assert_eq!(tokens("[abc]", Mode::Command), vec![word("[abc]")]);
    }

    #[test]
    fn redirections_pipes_and_separators() {
        assert_eq!(
            tokens("a 2>&1 *> x >> y 2>$null | b || c && d; e\nf", Mode::Command),
            vec![
                word("a"),
                Tok::Redirect("2>&1"),
                Tok::Redirect("*>"),
                word("x"),
                Tok::Redirect(">>"),
                word("y"),
                Tok::Redirect("2>"),
                Tok::Variable(var("null", None)),
                Tok::Pipe,
                word("b"),
                Tok::OrOr,
                word("c"),
                Tok::AndAnd,
                word("d"),
                Tok::Semi,
                word("e"),
                Tok::NewLine,
                word("f"),
            ]
        );
    }

    #[test]
    fn comments_and_continued_lines_are_skipped() {
        assert_eq!(tokens("a `\n b # note\nc <# block\n #> d", Mode::Command), vec![word("a"), word("b"), Tok::NewLine, word("c"), word("d")]);
        // (`#` inside a word is part of it in command mode)
        assert_eq!(tokens("a#b", Mode::Command), vec![word("a#b")]);
        let c: Vec<char> = "a  # x".chars().collect();
        let lines = newlines(&c);
        let t = Lexer::new(&c, &lines).next(1, Mode::Expression).unwrap();
        assert_eq!((t.kind, t.space_before), (Tok::End, true));
    }

    #[test]
    fn members_and_static_members() {
        assert_eq!(
            tokens("${a}?.b $d::e", Mode::Expression),
            vec![Tok::Variable(var("a", None)), Tok::QDot, word("b"), Tok::Variable(var("d", None)), Tok::ColonColon, word("e")]
        );
        // (`?` is part of a variable's name, as PowerShell reads it: `$a?.b` is the variable a?'s b)
        assert_eq!(tokens("$a?.b $global:x?", Mode::Expression), vec![Tok::Variable(var("a?", None)), Tok::Dot, word("b"), Tok::Variable(var("x?", Some("global")))]);
        // (After `.` the parser reads the member's name itself: a name, text, or a variable)
        let c: Vec<char> = "x.Name.Length x.\"$k\" x.$v x. ".chars().collect();
        let lines = newlines(&c);
        let lx = Lexer::new(&c, &lines);
        let name = lx.member(2).unwrap().unwrap();
        assert_eq!((name.kind, name.end), (word("Name"), 6));
        assert_eq!(lx.member(16).unwrap().unwrap().kind, Tok::Str { parts: vec![Part::Var(var("k", None))], expandable: true });
        assert_eq!(lx.member(23).unwrap().unwrap().kind, Tok::Variable(var("v", None)));
        assert_eq!(lx.member(28).unwrap(), None);
    }

    #[test]
    fn unclosed_text_says_so_with_its_line() {
        let c: Vec<char> = "a\n'b".chars().collect();
        let lines = newlines(&c);
        let error = Lexer::new(&c, &lines).next(2, Mode::Expression).unwrap_err();
        assert_eq!((error.line, error.message.as_str()), (2, "needs a closing ' for its text"));
        let c: Vec<char> = "@'\nnever closed".chars().collect();
        let lines = newlines(&c);
        assert_eq!(Lexer::new(&c, &lines).next(0, Mode::Expression).unwrap_err().message, "has a here-string that isn't closed");
    }

    #[test]
    fn every_backtick_escape() {
        let found = tokens("\"`n`t`r`0`a`b`e`f`v`q`u{263A}`u{zz}\"", Mode::Expression);
        assert_eq!(found, vec![Tok::Str { parts: vec![text("\n\t\r\0\u{7}\u{8}\u{1b}\u{c}\u{b}q\u{263a}u{zz}")], expandable: true }]);
        // (In a bare word too, and a backtick last escapes nothing)
        assert_eq!(tokens("a`tb`u{41} c`", Mode::Command), vec![word("a\tbA"), word("c")]);
        assert_eq!(escape('x'), 'x');
    }

    #[test]
    fn a_dollar_that_names_nothing_is_itself() {
        assert_eq!(tokens("\"a $ b $\"", Mode::Expression), vec![Tok::Str { parts: vec![text("a "), text("$"), text(" b "), text("$")], expandable: true }]);
        assert_eq!(tokens("a$ b$", Mode::Command), vec![Tok::Word(vec![text("a"), text("$")]), Tok::Word(vec![text("b"), text("$")])]);
        assert_eq!(tokens("\"$$ $^ $? ${a b}\"", Mode::Expression)[0], Tok::Str {
            parts: vec![Part::Var(var("$", None)), text(" "), Part::Var(var("^", None)), text(" "), Part::Var(var("?", None)), text(" "), Part::Var(var("a b", None))],
            expandable: true
        });
    }

    #[test]
    fn here_strings_with_text_after_the_opening_and_windows_line_ends() {
        assert_eq!(tokens("@'  ignored\r\nline\r\n'@", Mode::Expression), vec![Tok::Str { parts: vec![text("line")], expandable: false }]);
        assert_eq!(tokens("@\"\nx`\n\"@", Mode::Expression), vec![Tok::Str { parts: vec![text("x")], expandable: true }]);
        assert_eq!(tokens("@\"\n\"@", Mode::Expression), vec![Tok::Str { parts: vec![text("")], expandable: true }]);
        assert_eq!(tokens("@'\n'@", Mode::Expression), vec![Tok::Str { parts: vec![text("")], expandable: false }]);
        // (Curly quotes as PowerShell takes them)
        assert_eq!(tokens("\u{2018}a\u{2019} \u{201c}b\u{201d}", Mode::Expression), vec![
            Tok::Str { parts: vec![text("a")], expandable: false },
            Tok::Str { parts: vec![text("b")], expandable: true },
        ]);
    }

    #[test]
    fn characters_that_start_nothing() {
        assert_eq!(tokens("< ^ ~", Mode::Expression), vec![Tok::Unknown('<'), Tok::Unknown('^'), Tok::Unknown('~')]);
        assert_eq!(tokens("a < b", Mode::Command), vec![word("a"), Tok::Unknown('<'), word("b")]);
        // (A -word joined to more letters isn't an operator: -eqx; -a&&b ends at the &&)
        assert_eq!(tokens("-eqx -f -ab1", Mode::Expression), vec![Tok::Parameter { name: "eqx".into(), colon: false }, Tok::Op("f".into()), Tok::Parameter { name: "ab1".into(), colon: false }]);
        // (A word's quoted part or $ part with no text before it)
        assert_eq!(tokens("a$b$c x'y'", Mode::Command), vec![Tok::Word(vec![text("a"), Part::Var(var("b", None)), Part::Var(var("c", None))]), Tok::Word(vec![text("x"), text("y")])]);
        let c: Vec<char> = "$x'y'z".chars().collect();
        let lines = newlines(&c);
        assert_eq!(Lexer::new(&c, &lines).word_parts(2).unwrap(), (vec![text("y"), text("z")], 6));
        assert_eq!(tokens("-a&&b -c", Mode::Command), vec![Tok::Parameter { name: "a".into(), colon: false }, Tok::AndAnd, word("b"), Tok::Parameter { name: "c".into(), colon: false }]);
        assert_eq!(tokens("-x:C:\\a -y:/b -z;", Mode::Command), vec![
            Tok::Parameter { name: "x".into(), colon: true },
            word("C:\\a"),
            Tok::ParamWord(vec![text("-y:/b")]),
            Tok::Parameter { name: "z".into(), colon: false },
            Tok::Semi,
        ]);
    }

    #[test]
    fn errors_of_the_lexer_say_where() {
        let check = |source: &str, mode: Mode, line: usize, message: &str| {
            let c: Vec<char> = source.chars().collect();
            let lines = newlines(&c);
            let lx = Lexer::new(&c, &lines);
            let mut pos = 0;
            let error = loop {
                match lx.next(pos, mode) {
                    Ok(t) if t.kind == Tok::End => panic!("{source}: no error"),
                    Ok(t) => pos = t.end,
                    Err(e) => break e,
                }
            };
            assert_eq!((error.line, error.message.as_str()), (line, message), "{source}");
        };
        check("${never closed", Mode::Expression, 1, "needs '}'");
        check("\"$(never closed\"", Mode::Expression, 1, "needs a closing \" for its text");
        check("a b$(never", Mode::Command, 1, "needs ')' to close what it opened");
        check("\"text", Mode::Expression, 1, "needs a closing \" for its text");
        check("x\n@\"\nopen", Mode::Expression, 3, "has a here-string that isn't closed");
        let c: Vec<char> = "[a\n] [b".chars().collect();
        let lines = newlines(&c);
        let lx = Lexer::new(&c, &lines);
        assert_eq!(lx.type_literal(0).unwrap_err().message, "has a type that isn't closed");
        assert_eq!(lx.type_literal(5).unwrap_err().message, "needs ']'");
        assert_eq!(lx.attribute(0), None);
        assert_eq!(lx.attribute(2), None);
    }

    #[test]
    fn comments_are_kept_when_asked_for() {
        let c: Vec<char> = "a # one\n<# two\n  lines #>\nb#not\n".chars().collect();
        let lines = newlines(&c);
        let comments = Comments::default();
        let lx = Lexer::new(&c, &lines).keeping_comments(&comments);
        let mut pos = 0;
        while let Ok(t) = lx.next(pos, Mode::Command) {
            if t.kind == Tok::End {
                break;
            }
            pos = t.end;
        }
        assert_eq!(lx.take_comments_before(usize::MAX), vec![(1, " one".to_string()), (2, " two\n  lines ".to_string())]);
        // (A lexer not keeping them has none to give)
        assert!(Lexer::new(&c, &lines).take_comments_before(usize::MAX).is_empty());
        assert_eq!(lx.text(0, 1), "a");
        assert_eq!(Lexer::new(&c, &lines).bounded(3).text(0, 10), "a #");
    }
}
