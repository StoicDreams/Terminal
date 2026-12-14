//! Proxy Terminal's tokenizer: text in, tokens with their line and column out.
//!
//! What a piece of text is depends on where it stands: `{` starts a block or a map, `true` is a value after `let` and
//! a command at the start of a line, `[` starts a list in a value and is part of a pattern in a word, `-x` is a flag
//! or a word. So the parser drives the lexer, naming in a [`Mode`] what it expects next, and the lexer reads the one
//! token there in that mode. [`tokenize`] gives the tokens of a whole script, each read in the mode its place calls
//! for.

use crate::ast::{AssignOp, BinOp, RedirectKind};
use crate::parser::ParseError;
use crate::value::{Number as Num, parse_number};

/// What the parser expects next, which decides how the text there is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Between parts of a statement: spaces, line ends, comments and punctuation
    Structure,
    /// The start of a statement: its keyword, when it has one
    Statement,
    /// A stage of a pipeline: `!` and a space (negating it), `^` (a program), a value (an expression) or a word (a
    /// command). `stmt`: a statement's own stages, where `true` and `false` are the commands, not values.
    Stage { stmt: bool },
    /// A command's argument: a redirection, or the first part of a word
    Arg,
    /// The first part of a word, where `{` starts a value and `#` a comment
    WordStart,
    /// The next part of a word, where `{` and `#` are text
    WordRest,
    /// Inside double quotes: text with its escapes read, variables, `$(`, and the closing quote
    Str,
    /// Straight after a value: `.field` and `[`
    Accessor,
    /// An operand in an expression: a value, `!` or `-`
    Operand,
    /// After an operand: an operator
    Infix,
    /// A name: a letter or `_`, then letters, digits and `_`
    Name,
    /// A function's, parameter's or map key's name, which may hold `-`
    DashedName,
    /// An environment variable's name, which may hold `.`
    EnvName,
    /// A flag before a statement's value, as `switch -i`
    Flag,
    /// A parameter in `fn name(...)` and `params(...)`: `--` for a switch, `...` for the rest, or its name
    Param,
    /// A map's key: a name or text in quotes
    MapKey,
    /// Inside a switch: `case`, `default` or the closing `}`
    SwitchCase,
    /// After `let name`: `=`, `+=`, `-=`, `*=` or `/=`
    Assign,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    /// Spaces, tabs and lines carried on with `\`
    Space,
    /// `#` to the end of the line
    Comment,
    Newline,
    Eof,
    Semi,
    Pipe,
    OrOr,
    AndAnd,
    /// `&` on its own
    Amp,
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Colon,
    DoubleColon,
    Equals,
    /// `^` before a command: a program, even when a built-in command has the name
    Caret,
    /// `!` and a space before a pipeline: it succeeds when the pipeline fails
    Negate,
    /// `--` before a parameter: a switch
    DashDash,
    /// `...`, before the parameter that takes the rest
    Dots,
    Keyword(&'static str),
    Ident(String),
    Name(String),
    EnvName(String),
    Flag(String),
    Case,
    Default,
    Assign(AssignOp),
    Redirect(RedirectKind),
    /// Text written bare in a word
    Text(String),
    /// `'text'`, as written
    Quoted(String),
    /// `"` opening text that fills in its variables
    StrStart,
    /// Text inside double quotes, its escapes read
    StrText(String),
    /// `"` closing it
    StrEnd,
    /// `$name`
    Var(String),
    /// `$?` and `$1`: they take no `.field` after them
    SpecialVar(String),
    /// `$(`
    DollarParen,
    /// `${`
    DollarBrace,
    /// `.field` after a value
    Field(String),
    Number(Num),
    /// A bare word as a value: `true`, `false`, `null`, or text
    Bare(String),
    /// `!` before a value
    Bang,
    /// `-` before a value
    Minus,
    Op(BinOp),
    /// A character the mode doesn't read
    Other(char),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    /// Where it starts and ends in the text, in characters
    pub start: usize,
    pub end: usize,
    /// Its line and column, from 1
    pub line: usize,
    pub column: usize,
}

/// The tokens of a whole script, as the parser reads them: each in the mode its place calls for.
pub fn tokenize(source: &str) -> Result<Vec<Token>, ParseError> {
    crate::parser::tokens(source)
}

const KEYWORDS: &[&str] = &[
    "if", "else", "for", "while", "loop", "switch", "fn", "let", "global", "export", "unset", "try", "throw",
    "return", "exit", "break", "continue", "params", "script",
];

/// `eqi`, `nei` ...: operators written as words, each followed by a space
const WORD_OPS: &[(&str, BinOp)] = &[
    ("eqi", BinOp::EqI),
    ("nei", BinOp::NeI),
    ("lti", BinOp::LtI),
    ("gti", BinOp::GtI),
    ("lei", BinOp::LeI),
    ("gei", BinOp::GeI),
    ("ini", BinOp::InI),
    ("not-ini", BinOp::NotInI),
    ("in", BinOp::In),
    ("not-in", BinOp::NotIn),
];

/// Redirections, longest first where one starts another
const REDIRECTS: &[(&str, RedirectKind)] = &[
    ("2>&1", RedirectKind::ErrToOut),
    ("2>>", RedirectKind::Err { append: true }),
    ("2>", RedirectKind::Err { append: false }),
    ("&>>", RedirectKind::Both { append: true }),
    ("&>", RedirectKind::Both { append: false }),
    (">>", RedirectKind::Out { append: true }),
    ("1>>", RedirectKind::Out { append: true }),
    (">", RedirectKind::Out { append: false }),
    ("1>", RedirectKind::Out { append: false }),
    ("<", RedirectKind::In),
];

pub fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

pub fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// What may follow `$` for it to read a variable (else `$` is text)
fn starts_variable(c: char) -> bool {
    is_ident_start(c) || matches!(c, '{' | '(' | '?') || c.is_ascii_digit()
}

type R<T> = Result<T, ParseError>;

pub struct Lexer {
    chars: Vec<char>,
    pos: usize,
    /// Where each line starts, for lines and columns
    line_starts: Vec<usize>,
    /// The tokens read so far, when kept for `tokenize`
    kept: Option<Vec<Token>>,
    /// How many tokens were read: the parser's work, which its tests hold to the text's length.
    work: std::cell::Cell<usize>,
}

impl Lexer {
    pub fn new(source: &str) -> Lexer {
        let chars: Vec<char> = source.chars().collect();
        let mut line_starts = vec![0];
        line_starts.extend(chars.iter().enumerate().filter(|(_, c)| **c == '\n').map(|(i, _)| i + 1));
        Lexer { chars, pos: 0, line_starts, kept: None, work: std::cell::Cell::new(0) }
    }

    /// Keeps every token read from here on, for `taken`.
    pub fn keep_tokens(&mut self) {
        self.kept = Some(Vec::new());
    }

    pub fn taken(&mut self) -> Vec<Token> {
        self.kept.take().unwrap_or_default()
    }

    /// The tokens read so far, as the parser's work.
    pub fn work(&self) -> usize {
        self.work.get()
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Goes back to where `pos` gave, to read the text again (in another mode).
    pub fn reset(&mut self, pos: usize) {
        self.pos = pos;
        if let Some(kept) = &mut self.kept {
            while kept.last().is_some_and(|t| t.start >= pos) {
                kept.pop();
            }
        }
    }

    /// Moves past a token `peek` gave.
    pub fn bump(&mut self, token: &Token) {
        self.pos = token.end;
        if let Some(kept) = &mut self.kept {
            kept.push(token.clone());
        }
    }

    pub fn next(&mut self, mode: Mode) -> R<Token> {
        let token = self.peek(mode)?;
        self.bump(&token);
        Ok(token)
    }

    /// The text between two places, as written.
    pub fn text(&self, start: usize, end: usize) -> String {
        self.chars[start.min(self.chars.len())..end.min(self.chars.len())].iter().collect()
    }

    /// A token's first character, for saying what was found.
    pub fn first_char(&self, token: &Token) -> char {
        self.chars.get(token.start).copied().unwrap_or(' ')
    }

    pub fn line_at(&self, pos: usize) -> usize {
        self.line_starts.partition_point(|&start| start <= pos)
    }

    pub fn error_at(&self, pos: usize, message: impl Into<String>) -> ParseError {
        let line = self.line_at(pos);
        ParseError {
            line,
            column: pos - self.line_starts[line - 1] + 1,
            message: message.into(),
            incomplete: pos >= self.chars.len(),
        }
    }

    /// The token at the current place, read as `mode` says, without moving past it.
    pub fn peek(&self, mode: Mode) -> R<Token> {
        self.work.set(self.work.get() + 1);
        let p = self.pos;
        match mode {
            Mode::Structure => Ok(self.structure(p)),
            Mode::Statement => Ok(self.keyword(p).unwrap_or_else(|| self.structure(p))),
            Mode::Stage { stmt } => self.stage(p, stmt),
            Mode::Arg => match self.redirect(p) {
                Some(token) => Ok(token),
                None => self.word(p, true),
            },
            Mode::WordStart => self.word(p, true),
            Mode::WordRest => self.word(p, false),
            Mode::Str => self.string(p),
            Mode::Accessor => Ok(self.accessor(p)),
            Mode::Operand => self.operand(p),
            Mode::Infix => Ok(self.infix(p)),
            Mode::Name => Ok(self.ident(p).unwrap_or_else(|| self.structure(p))),
            Mode::DashedName => Ok(self.dashed_name(p).unwrap_or_else(|| self.structure(p))),
            Mode::EnvName => Ok(self.env_name(p).unwrap_or_else(|| self.structure(p))),
            Mode::Flag => Ok(self.flag(p).unwrap_or_else(|| self.structure(p))),
            Mode::Param => Ok(if self.starts_with(p, "--") {
                self.token(TokenKind::DashDash, p, p + 2)
            } else if self.starts_with(p, "...") {
                self.token(TokenKind::Dots, p, p + 3)
            } else {
                self.dashed_name(p).unwrap_or_else(|| self.structure(p))
            }),
            Mode::MapKey => match self.at(p) {
                Some('"') => Ok(self.token(TokenKind::StrStart, p, p + 1)),
                Some('\'') => self.quoted(p),
                _ => Ok(self.dashed_name(p).unwrap_or_else(|| self.structure(p))),
            },
            Mode::SwitchCase => Ok(if self.starts_with(p, "case") {
                self.token(TokenKind::Case, p, p + 4)
            } else if self.starts_with(p, "default") {
                self.token(TokenKind::Default, p, p + 7)
            } else {
                self.structure(p)
            }),
            Mode::Assign => Ok(self.assign(p).unwrap_or_else(|| self.structure(p))),
        }
    }

    fn at(&self, p: usize) -> Option<char> {
        self.chars.get(p).copied()
    }

    fn starts_with(&self, p: usize, text: &str) -> bool {
        text.chars().enumerate().all(|(i, c)| self.chars.get(p + i) == Some(&c))
    }

    /// How far from `p` the characters `keep` takes run.
    fn run(&self, p: usize, keep: impl Fn(char) -> bool) -> usize {
        let mut end = p;
        while self.at(end).is_some_and(&keep) {
            end += 1;
        }
        end
    }

    fn token(&self, kind: TokenKind, start: usize, end: usize) -> Token {
        let line = self.line_at(start);
        Token { kind, start, end, line, column: start - self.line_starts[line - 1] + 1 }
    }

    /// A line carried on: `\` at the end of a line, giving its length.
    fn continuation(&self, p: usize) -> Option<usize> {
        if self.starts_with(p, "\\\n") {
            Some(2)
        } else if self.starts_with(p, "\\\r\n") {
            Some(3)
        } else {
            None
        }
    }

    /// Spaces, line ends, comments and punctuation; any other character on its own.
    fn structure(&self, p: usize) -> Token {
        let Some(c) = self.at(p) else { return self.token(TokenKind::Eof, p, p) };
        let next = self.at(p + 1);
        let (kind, len) = match c {
            ' ' | '\t' | '\r' | '\\' if c != '\\' || self.continuation(p).is_some() => {
                let mut end = p;
                loop {
                    if matches!(self.at(end), Some(' ' | '\t' | '\r')) {
                        end += 1;
                    } else if let Some(len) = self.continuation(end) {
                        end += len;
                    } else {
                        break;
                    }
                }
                return self.token(TokenKind::Space, p, end);
            }
            '#' => return self.token(TokenKind::Comment, p, self.run(p, |c| c != '\n')),
            '\n' => (TokenKind::Newline, 1),
            ';' => (TokenKind::Semi, 1),
            '|' if next == Some('|') => (TokenKind::OrOr, 2),
            '|' => (TokenKind::Pipe, 1),
            '&' if next == Some('&') => (TokenKind::AndAnd, 2),
            '&' => (TokenKind::Amp, 1),
            '{' => (TokenKind::LBrace, 1),
            '}' => (TokenKind::RBrace, 1),
            '(' => (TokenKind::LParen, 1),
            ')' => (TokenKind::RParen, 1),
            '[' => (TokenKind::LBracket, 1),
            ']' => (TokenKind::RBracket, 1),
            ',' => (TokenKind::Comma, 1),
            ':' if next == Some(':') => (TokenKind::DoubleColon, 2),
            ':' => (TokenKind::Colon, 1),
            '=' => (TokenKind::Equals, 1),
            c => (TokenKind::Other(c), 1),
        };
        self.token(kind, p, p + len)
    }

    /// Whether what follows `p` is a space, a name and an assignment (`= `, `+=` and the like, not `==`).
    fn assigns_after(&self, p: usize) -> bool {
        let mut at = p;
        let spaces = |mut at: usize| {
            while self.at(at).is_some_and(|c| c == ' ' || c == '\t') {
                at += 1;
            }
            at
        };
        let start = spaces(at);
        if start == at {
            return false;
        }
        at = start;
        while self.at(at).is_some_and(|c| c.is_alphanumeric() || c == '_') {
            at += 1;
        }
        if at == start {
            return false;
        }
        at = spaces(at);
        match (self.at(at), self.at(at + 1)) {
            (Some('='), next) => next != Some('='),
            (Some('+' | '-' | '*' | '/' | '%'), Some('=')) => true,
            _ => false,
        }
    }

    /// A keyword, when the word at `p` is one and ends there.
    fn keyword(&self, p: usize) -> Option<Token> {
        KEYWORDS.iter().copied().find_map(|k| {
            let end = p + k.len();
            let ends = match self.at(end) {
                None => true,
                Some(c) => c.is_whitespace() || matches!(c, ';' | '{' | '(' | '}' | ')'),
            };
            // (`script` is a statement only as `script name = …`: anything else is the command of that name)
            let assigns = k != "script" || self.assigns_after(end);
            (self.starts_with(p, k) && ends && assigns).then(|| self.token(TokenKind::Keyword(k), p, end))
        })
    }

    /// A stage starts a value when it starts with `$`, a quote or a bracket, is a number, or is `true`, `false` or
    /// `null` (`null` only, as a statement's own stage); else it's a command.
    fn stage(&self, p: usize, stmt: bool) -> R<Token> {
        let Some(c) = self.at(p) else { return Ok(self.token(TokenKind::Eof, p, p)) };
        let next = self.at(p + 1);
        match c {
            '!' if matches!(next, Some(' ' | '\t')) => Ok(self.token(TokenKind::Negate, p, p + 1)),
            '!' if next.is_none_or(char::is_whitespace) => self.word(p, true),
            '!' | '$' | '"' | '\'' | '(' | '[' | '{' => self.operand(p),
            '^' => Ok(self.token(TokenKind::Caret, p, p + 1)),
            c if c.is_ascii_digit() || c == '-' || c == '.' => {
                // (The whole word must read as a number, up to a range's `..`, as `7z` and `-x` don't)
                let end = self.run(p, |c| !c.is_whitespace() && !"|;&)}".contains(c));
                let word = self.text(p, end);
                let number = word.split("..").next().unwrap_or_default();
                if parse_number(number).is_some() { self.operand(p) } else { self.word(p, true) }
            }
            _ => {
                let value = ["true", "false", "null"].iter().any(|k| {
                    // (A statement's own `true` and `false` are the commands, which succeed and fail)
                    (*k == "null" || !stmt)
                        && self.starts_with(p, k)
                        && !self.at(p + k.len()).is_some_and(|c| is_ident(c) || c == '-' || c == '.')
                });
                if value { self.operand(p) } else { self.word(p, true) }
            }
        }
    }

    fn redirect(&self, p: usize) -> Option<Token> {
        REDIRECTS
            .iter()
            .find(|(text, _)| self.starts_with(p, text))
            .map(|(text, kind)| self.token(TokenKind::Redirect(*kind), p, p + text.chars().count()))
    }

    /// A part of a word, or what ends the word.
    fn word(&self, p: usize, start: bool) -> R<Token> {
        let Some(c) = self.at(p) else { return Ok(self.token(TokenKind::Eof, p, p)) };
        let next = self.at(p + 1);
        match c {
            '{' if start => Ok(self.token(TokenKind::LBrace, p, p + 1)),
            '#' if start => Ok(self.structure(p)),
            ' ' | '\t' | '\r' | '\n' | ';' | '|' | ')' | '}' => Ok(self.structure(p)),
            '\\' if matches!(next, Some('\n' | '\r')) => Ok(self.structure(p)),
            '<' | '>' => Ok(self.token(TokenKind::Other(c), p, p + 1)),
            '&' if next == Some('&') => Ok(self.structure(p)),
            // (A redirection, `&>`, which the command reads next)
            '&' if next == Some('>') => Ok(self.token(TokenKind::Other(c), p, p + 1)),
            '&' => Err(self.error_at(p, "has '&': running in the background isn't supported; quote it to mean '&'")),
            '\'' => self.quoted(p),
            '"' => Ok(self.token(TokenKind::StrStart, p, p + 1)),
            '$' if next.is_some_and(starts_variable) => self.variable(p),
            '(' => Ok(self.token(TokenKind::LParen, p, p + 1)),
            _ => {
                let mut end = p + 1;
                while let Some(c) = self.at(end) {
                    let next = self.at(end + 1);
                    let ends = match c {
                        ' ' | '\t' | '\r' | '\n' | ';' | '|' | '<' | '>' | ')' | '}' | '&' | '\'' | '"' | '(' => true,
                        '\\' => matches!(next, Some('\n' | '\r')),
                        '$' => next.is_some_and(starts_variable),
                        _ => false,
                    };
                    if ends {
                        break;
                    }
                    end += 1;
                }
                Ok(self.token(TokenKind::Text(self.text(p, end)), p, end))
            }
        }
    }

    /// `'text'`, taken as written.
    fn quoted(&self, p: usize) -> R<Token> {
        let end = self.run(p + 1, |c| c != '\'');
        if end >= self.chars.len() {
            return Err(self.error_at(end, "needs a closing ' for its text"));
        }
        Ok(self.token(TokenKind::Quoted(self.text(p + 1, end)), p, end + 1))
    }

    /// `$name`, `$?`, `$1`, `$(` or `${`, at a `$` that starts one.
    fn variable(&self, p: usize) -> R<Token> {
        match self.at(p + 1) {
            Some('(') => Ok(self.token(TokenKind::DollarParen, p, p + 2)),
            Some('{') => Ok(self.token(TokenKind::DollarBrace, p, p + 2)),
            Some(c) if c == '?' || c.is_ascii_digit() => {
                Ok(self.token(TokenKind::SpecialVar(c.to_string()), p, p + 2))
            }
            Some(c) if is_ident_start(c) => {
                let end = self.run(p + 1, is_ident);
                Ok(self.token(TokenKind::Var(self.text(p + 1, end)), p, end))
            }
            _ => Err(self.error_at(p + 1, "needs a name")),
        }
    }

    /// Inside double quotes.
    fn string(&self, p: usize) -> R<Token> {
        match self.at(p) {
            None => return Err(self.error_at(p, "needs a closing \" for its text")),
            Some('"') => return Ok(self.token(TokenKind::StrEnd, p, p + 1)),
            Some('$') if self.at(p + 1).is_some_and(starts_variable) => return self.variable(p),
            _ => {}
        }
        let mut text = String::new();
        let mut end = p;
        while let Some(c) = self.at(end) {
            match c {
                '"' => break,
                '$' if self.at(end + 1).is_some_and(starts_variable) => break,
                '\\' if self.at(end + 1) == Some('u') && self.at(end + 2) == Some('{') => {
                    // (\u{1b}: a character by its code, as Rust writes one)
                    let mut close = end + 3;
                    while self.at(close).is_some_and(|c| c.is_ascii_hexdigit()) {
                        close += 1;
                    }
                    let digits: String = (end + 3..close).filter_map(|i| self.at(i)).collect();
                    match (self.at(close), u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32)) {
                        (Some('}'), Some(c)) => {
                            text.push(c);
                            end = close + 1;
                        }
                        _ => {
                            text.push('\\');
                            end += 1;
                        }
                    }
                }
                '\\' => {
                    let escaped = match self.at(end + 1) {
                        Some('n') => Some('\n'),
                        Some('t') => Some('\t'),
                        Some('r') => Some('\r'),
                        Some('e') => Some('\u{1b}'),
                        Some('0') => Some('\0'),
                        Some(c @ ('"' | '$' | '\\' | '`')) => Some(c),
                        _ => None,
                    };
                    match escaped {
                        Some(e) => {
                            text.push(e);
                            end += 2;
                        }
                        // (Any other `\` is itself, as in `C:\Users`)
                        None => {
                            text.push('\\');
                            end += 1;
                        }
                    }
                }
                c => {
                    text.push(c);
                    end += 1;
                }
            }
        }
        Ok(self.token(TokenKind::StrText(text), p, end))
    }

    fn accessor(&self, p: usize) -> Token {
        if self.at(p) == Some('.') && self.at(p + 1).is_some_and(is_ident_start) {
            let end = self.run(p + 1, is_ident);
            return self.token(TokenKind::Field(self.text(p + 1, end)), p, end);
        }
        self.structure(p)
    }

    fn operand(&self, p: usize) -> R<Token> {
        let Some(c) = self.at(p) else { return Ok(self.token(TokenKind::Eof, p, p)) };
        let next = self.at(p + 1);
        Ok(match c {
            '!' if next == Some('=') => self.token(TokenKind::Op(BinOp::Ne), p, p + 2),
            '!' => self.token(TokenKind::Bang, p, p + 1),
            '-' if !next.is_some_and(|n| n.is_ascii_digit() || n == '.') => self.token(TokenKind::Minus, p, p + 1),
            '$' => return self.variable(p),
            '"' => self.token(TokenKind::StrStart, p, p + 1),
            '\'' => return self.quoted(p),
            c if c.is_ascii_digit() || c == '-' || c == '.' => {
                let mut end = if c == '-' { p + 1 } else { p };
                while let Some(d) = self.at(end) {
                    let fraction = d == '.' && self.at(end + 1).is_some_and(|n| n.is_ascii_digit());
                    if d.is_ascii_alphanumeric() || fraction {
                        end += 1;
                    } else {
                        break;
                    }
                }
                let text = self.text(p, end);
                match parse_number(&text) {
                    Some(n) => self.token(TokenKind::Number(n), p, end),
                    None => return Err(self.error_at(end, format!("can't read '{text}' as a number"))),
                }
            }
            c if is_ident_start(c) || c == '/' || c == '~' => {
                let mut end = p;
                while self.at(end).is_some_and(|c| is_ident(c) || "-./:~".contains(c)) && !self.starts_with(end, "..")
                {
                    end += 1;
                }
                self.token(TokenKind::Bare(self.text(p, end)), p, end)
            }
            _ => self.structure(p),
        })
    }

    fn infix(&self, p: usize) -> Token {
        let Some(c) = self.at(p) else { return self.token(TokenKind::Eof, p, p) };
        let next = self.at(p + 1);
        let op = |op, len| Some((TokenKind::Op(op), len));
        let found = match (c, next) {
            ('=', Some('=')) => op(BinOp::Eq, 2),
            ('=', Some('~')) => op(BinOp::Match, 2),
            ('!', Some('=')) => op(BinOp::Ne, 2),
            ('!', Some('~')) => op(BinOp::NotMatch, 2),
            ('<', Some('=')) => op(BinOp::Le, 2),
            ('>', Some('=')) => op(BinOp::Ge, 2),
            ('<', _) => op(BinOp::Lt, 1),
            ('>', _) => op(BinOp::Gt, 1),
            ('.', Some('.')) => op(BinOp::Range, 2),
            ('+' | '-' | '*' | '/', Some('=')) => self.assign(p).map(|t| (t.kind, 2)),
            ('+', _) => op(BinOp::Add, 1),
            // (`-` is subtraction before a space or a value; `-x` is a flag)
            ('-', Some(n)) if n.is_whitespace() || n.is_ascii_digit() || n == '$' || n == '(' => op(BinOp::Sub, 1),
            ('*', _) => op(BinOp::Mul, 1),
            ('/', _) => op(BinOp::Div, 1),
            ('%', n) if n != Some('=') => op(BinOp::Rem, 1),
            _ => WORD_OPS.iter().find_map(|(word, binop)| {
                let len = word.len();
                let spaced = self.at(p + len).is_some_and(char::is_whitespace);
                (self.starts_with(p, word) && spaced).then_some((TokenKind::Op(*binop), len))
            }),
        };
        match found {
            Some((kind, len)) => self.token(kind, p, p + len),
            None => self.structure(p),
        }
    }

    fn ident(&self, p: usize) -> Option<Token> {
        if !self.at(p).is_some_and(is_ident_start) {
            return None;
        }
        let end = self.run(p, is_ident);
        Some(self.token(TokenKind::Ident(self.text(p, end)), p, end))
    }

    fn dashed_name(&self, p: usize) -> Option<Token> {
        let end = self.run(p, |c| is_ident(c) || c == '-');
        (end > p).then(|| self.token(TokenKind::Name(self.text(p, end)), p, end))
    }

    fn env_name(&self, p: usize) -> Option<Token> {
        let end = self.run(p, |c| is_ident(c) || c == '.');
        (end > p).then(|| self.token(TokenKind::EnvName(self.text(p, end)), p, end))
    }

    /// `-name` followed by a space.
    fn flag(&self, p: usize) -> Option<Token> {
        if self.at(p) != Some('-') {
            return None;
        }
        let end = self.run(p + 1, |c| is_ident(c) || c == '-');
        (end > p + 1 && self.at(end).is_some_and(char::is_whitespace))
            .then(|| self.token(TokenKind::Flag(self.text(p, end)), p, end))
    }

    fn assign(&self, p: usize) -> Option<Token> {
        let (op, len) = match (self.at(p)?, self.at(p + 1)) {
            ('+', Some('=')) => (AssignOp::Add, 2),
            ('-', Some('=')) => (AssignOp::Sub, 2),
            ('*', Some('=')) => (AssignOp::Mul, 2),
            ('/', Some('=')) => (AssignOp::Div, 2),
            ('=', _) => (AssignOp::Set, 1),
            _ => return None,
        };
        Some(self.token(TokenKind::Assign(op), p, p + len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str, mode: Mode) -> TokenKind {
        Lexer::new(source).peek(mode).unwrap_or_else(|e| panic!("{source}: {e}")).kind
    }

    fn kinds(source: &str) -> Vec<TokenKind> {
        tokenize(source).unwrap_or_else(|e| panic!("{source}: {e}")).into_iter().map(|t| t.kind).collect()
    }

    fn text(t: &str) -> TokenKind {
        TokenKind::Text(t.into())
    }

    #[test]
    fn a_command_line_reads_as_words_spaces_and_punctuation() {
        use TokenKind::*;
        assert_eq!(
            kinds("cargo build --release | where { $it } && echo ok; ls"),
            [
                text("cargo"),
                Space,
                text("build"),
                Space,
                text("--release"),
                Space,
                Pipe,
                Space,
                text("where"),
                Space,
                LBrace,
                Space,
                Var("it".into()),
                Space,
                RBrace,
                Space,
                AndAnd,
                Space,
                text("echo"),
                Space,
                text("ok"),
                Semi,
                Space,
                text("ls"),
                Eof,
            ]
        );
    }

    #[test]
    fn tokens_have_their_line_and_column() {
        let tokens = tokenize("echo a\n  # note\n  ls -l").unwrap();
        let at = |kind: TokenKind| tokens.iter().find(|t| t.kind == kind).map(|t| (t.line, t.column)).unwrap();
        assert_eq!(at(text("a")), (1, 6));
        assert_eq!(at(TokenKind::Comment), (2, 3));
        assert_eq!(at(text("ls")), (3, 3));
        assert_eq!(at(text("-l")), (3, 6));
    }

    #[test]
    fn a_word_is_its_parts_run_together() {
        use TokenKind::*;
        assert_eq!(
            kinds(r#"echo a'b c'"d $x"$y.name(pwd)"#),
            [
                text("echo"),
                Space,
                text("a"),
                Quoted("b c".into()),
                StrStart,
                StrText("d ".into()),
                Var("x".into()),
                StrEnd,
                Var("y".into()),
                Field("name".into()),
                LParen,
                text("pwd"),
                RParen,
                Eof,
            ]
        );
        // (`#` and `{` inside a word, and `$` before no name, are text)
        assert_eq!(kinds("echo a#b{c$"), [text("echo"), Space, text("a#b{c$"), Eof]);
    }

    #[test]
    fn double_quotes_read_escapes_and_split_at_what_fills_in() {
        use TokenKind::*;
        assert_eq!(
            kinds(r#""a\t$b ${c} $(d) \$e $1 C:\Users""#),
            [
                StrStart,
                StrText("a\t".into()),
                Var("b".into()),
                StrText(" ".into()),
                DollarBrace,
                Ident("c".into()),
                RBrace,
                StrText(" ".into()),
                DollarParen,
                text("d"),
                RParen,
                StrText(" $e ".into()),
                SpecialVar("1".into()),
                StrText(" C:\\Users".into()),
                StrEnd,
                Eof,
            ]
        );
    }

    #[test]
    fn redirections_are_read_where_an_argument_starts() {
        use TokenKind::*;
        for (source, kind) in [
            ("2>&1", RedirectKind::ErrToOut),
            ("2>> e", RedirectKind::Err { append: true }),
            ("&> both", RedirectKind::Both { append: false }),
            (">> out", RedirectKind::Out { append: true }),
            ("1> out", RedirectKind::Out { append: false }),
            ("< in", RedirectKind::In),
        ] {
            assert_eq!(read(source, Mode::Arg), Redirect(kind), "{source}");
        }
        // (In a word's first part `2` is text, as in `echo a2>x`)
        assert_eq!(read("2>x", Mode::WordStart), text("2"));
        let out = Redirect(RedirectKind::Out { append: false });
        assert_eq!(kinds("echo a2>x"), [text("echo"), Space, text("a2"), out, text("x"), Eof]);
    }

    #[test]
    fn a_stage_starts_a_value_or_a_command_by_what_it_starts_with() {
        use TokenKind::*;
        assert_eq!(read("-3", Mode::Stage { stmt: true }), Number(Num::Int(-3)));
        assert_eq!(read("1..5", Mode::Stage { stmt: true }), Number(Num::Int(1)));
        assert_eq!(read("7z x", Mode::Stage { stmt: true }), text("7z"));
        assert_eq!(read("-x", Mode::Stage { stmt: true }), text("-x"));
        // (`true` and `false` are commands as a statement's own stages, values elsewhere)
        assert_eq!(read("true", Mode::Stage { stmt: true }), text("true"));
        assert_eq!(read("true", Mode::Stage { stmt: false }), Bare("true".into()));
        assert_eq!(read("null", Mode::Stage { stmt: true }), Bare("null".into()));
        assert_eq!(read("truecrypt", Mode::Stage { stmt: false }), text("truecrypt"));
        assert_eq!(read("^ls", Mode::Stage { stmt: true }), Caret);
        assert_eq!(read("! ls", Mode::Stage { stmt: true }), Negate);
        assert_eq!(read("!$x", Mode::Stage { stmt: true }), Bang);
        assert_eq!(read("[1]", Mode::Stage { stmt: true }), LBracket);
        assert_eq!(read("[ab]*", Mode::WordStart), text("[ab]*"));
    }

    #[test]
    fn braces_start_a_value_only_at_a_word_start() {
        assert_eq!(read("{ a }", Mode::WordStart), TokenKind::LBrace);
        assert_eq!(read("{a} b", Mode::WordRest), text("{a"));
        assert_eq!(read("# note", Mode::WordStart), TokenKind::Comment);
        assert_eq!(read("#tag", Mode::WordRest), text("#tag"));
    }

    #[test]
    fn keywords_end_where_their_word_does() {
        assert_eq!(read("if(x)", Mode::Statement), TokenKind::Keyword("if"));
        assert_eq!(read("for x", Mode::Statement), TokenKind::Keyword("for"));
        assert_eq!(read("format x", Mode::Statement), TokenKind::Other('f'));
        assert_eq!(read("letter", Mode::Statement), TokenKind::Other('l'));
    }

    #[test]
    fn operators_are_read_after_an_operand() {
        use TokenKind::*;
        for (source, op) in [
            ("== 1", BinOp::Eq),
            ("=~ x", BinOp::Match),
            ("!~ x", BinOp::NotMatch),
            ("<= 1", BinOp::Le),
            ("> 1", BinOp::Gt),
            ("..5", BinOp::Range),
            ("- 1", BinOp::Sub),
            ("-1", BinOp::Sub),
            ("% 2", BinOp::Rem),
            ("eqi 'a'", BinOp::EqI),
            ("not-ini $x", BinOp::NotInI),
            ("in $x", BinOp::In),
        ] {
            assert_eq!(read(source, Mode::Infix), Op(op), "{source}");
        }
        assert_eq!(read("+= 1", Mode::Infix), Assign(AssignOp::Add));
        // (A word operator needs a space after it; `-x` is no subtraction)
        assert_eq!(read("index", Mode::Infix), Other('i'));
        assert_eq!(read("-x", Mode::Infix), Other('-'));
    }

    #[test]
    fn operands_are_values_or_signs() {
        use TokenKind::*;
        assert_eq!(read("!x", Mode::Operand), Bang);
        assert_eq!(read("!= x", Mode::Operand), Op(BinOp::Ne));
        assert_eq!(read("-$x", Mode::Operand), Minus);
        assert_eq!(read("-2.5", Mode::Operand), Number(Num::Float(-2.5)));
        assert_eq!(read("0x1F", Mode::Operand), Number(Num::Int(31)));
        assert_eq!(read("~/src..x", Mode::Operand), Bare("~/src".into()));
        assert_eq!(read("'a b'", Mode::Operand), Quoted("a b".into()));
        assert!(Lexer::new("12ab").peek(Mode::Operand).unwrap_err().message.contains("'12ab' as a number"));
    }

    #[test]
    fn names_flags_and_keys_take_their_own_characters() {
        use TokenKind::*;
        assert_eq!(read("my-fn(", Mode::DashedName), Name("my-fn".into()));
        assert_eq!(read("my-fn(", Mode::Name), Ident("my".into()));
        assert_eq!(read("PATH.x=1", Mode::EnvName), EnvName("PATH.x".into()));
        assert_eq!(read("-i $x", Mode::Flag), Flag("-i".into()));
        assert_eq!(read("-i$x", Mode::Flag), Other('-'));
        assert_eq!(read("--loud)", Mode::Param), DashDash);
        assert_eq!(read("...rest)", Mode::Param), Dots);
        assert_eq!(read("'a b': 1", Mode::MapKey), Quoted("a b".into()));
        assert_eq!(read("cases", Mode::SwitchCase), Case);
        assert_eq!(read("/= 2", Mode::Assign), Assign(AssignOp::Div));
        assert_eq!(read(":: x", Mode::Structure), DoubleColon);
        assert_eq!(read(".name", Mode::Accessor), Field("name".into()));
    }

    #[test]
    fn a_line_carried_on_and_comments_are_space() {
        use TokenKind::*;
        let carried = kinds("echo a \\\n  b # end");
        assert_eq!(carried, [text("echo"), Space, text("a"), Space, text("b"), Space, Comment, Eof]);
        assert_eq!(kinds("echo a\r\nls"), [text("echo"), Space, text("a"), Space, Newline, text("ls"), Eof]);
    }

    #[test]
    fn text_left_open_says_what_closes_it() {
        let open = [("echo 'abc", "closing '"), ("echo \"abc", "closing \""), ("echo a & b", "background")];
        for (source, message) in open {
            let error = tokenize(source).unwrap_err();
            assert!(error.message.contains(message), "{source}: {error:?}");
        }
        assert!(tokenize("echo 'abc").unwrap_err().incomplete);
        assert_eq!(Lexer::new("$ x").peek(Mode::Operand).unwrap_err().column, 2);
    }

    #[test]
    fn tokenize_keeps_only_what_the_parse_settled_on() {
        // (A brace is first tried as a map's key, then read again as a block)
        use TokenKind::*;
        assert_eq!(kinds("{a}"), [LBrace, text("a"), RBrace, Eof]);
        assert_eq!(kinds("{a: 1}"), [LBrace, Name("a".into()), Colon, Space, Number(Num::Int(1)), RBrace, Eof]);
    }
}
