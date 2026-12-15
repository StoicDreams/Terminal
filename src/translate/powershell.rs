//! Reads PowerShell into its statements, for the translator to write in Proxy Terminal's language.
//!
//! PowerShell is read as PowerShell reads it: a statement starting with a name is a command whose words are
//! arguments (`-Name` a parameter), and one starting with a value is an expression with `-eq`, `-and` and the rest.
//! The text is read as tokens by `ps_lexer`, in the mode each place asks for.

use super::ps_lexer::{self, Lexer, Mode, Part, Tok, Token};

#[derive(Debug, Clone, PartialEq)]
pub struct PsError {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct Block {
    pub stmts: Vec<S>,
}

#[derive(Debug, Clone)]
pub struct S {
    pub kind: K,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum K {
    Chain(Chain),
    Assign { target: Expr, op: String, value: Box<Value> },
    If { clauses: Vec<(Chain, Block)>, otherwise: Option<Block> },
    Foreach { var: String, items: Chain, body: Block },
    For { init: Option<Box<S>>, cond: Option<Chain>, step: Option<Box<S>>, body: Block },
    While { cond: Chain, body: Block },
    Do { body: Block, cond: Chain, until: bool },
    Switch { value: Chain, options: Vec<String>, cases: Vec<(Option<Expr>, Block)> },
    Function { name: String, params: Params, body: Block },
    Params(Params),
    Try { body: Block, catch: Option<Block>, finally: Option<Block> },
    Throw(Option<Chain>),
    Return(Option<Chain>),
    Exit(Option<Chain>),
    Break,
    Continue,
    /// A function's `begin`, `process` or `end` block
    Phase(String, Block),
    /// `trap { ... }`: run when an error stops the script
    Trap(Block),
    /// A comment, carried to the translation: its text without `#` (each line of a `<# #>` block)
    Comment(String),
    /// `class Name { ... }`: its properties and methods, and whether any is an instance's (not static)
    Class(Class),
    /// Something read but never translated, named
    Unsupported(String),
}

/// A class: its static properties and methods (a constructor is an instance's).
#[derive(Debug, Clone)]
pub struct Class {
    pub name: String,
    pub props: Vec<ClassProp>,
    pub methods: Vec<ClassMethod>,
    /// Whether it has a property or method that isn't static (or a constructor, or a base class)
    pub instance: bool,
}

/// `static [type] $name = default`
#[derive(Debug, Clone)]
pub struct ClassProp {
    pub name: String,
    pub ty: Option<String>,
    pub default: Option<Expr>,
}

/// `static [type] Name(params) { body }`
#[derive(Debug, Clone)]
pub struct ClassMethod {
    pub name: String,
    /// The type it returns as written (`void`, `string`), none when not written
    pub ty: Option<String>,
    pub params: Params,
    pub body: Block,
}

/// What an assignment, a map's entry or `(...)` holds: a pipeline, or a statement used as a value.
#[derive(Debug, Clone)]
pub enum Value {
    Chain(Chain),
    Stmt(S),
}

#[derive(Debug, Clone)]
pub struct Chain {
    pub first: Pipeline,
    /// `true` for `&&`, `false` for `||`
    pub rest: Vec<(bool, Pipeline)>,
}

#[derive(Debug, Clone)]
pub struct Pipeline {
    pub elements: Vec<Element>,
}

#[derive(Debug, Clone)]
pub enum Element {
    Expr(Expr, Vec<Redirect>),
    Command(Command),
}

#[derive(Debug, Clone)]
pub struct Command {
    pub call: Call,
    pub args: Vec<Arg>,
    pub redirects: Vec<Redirect>,
    /// The text of each argument that's values joined by commas (`a,b`) or `-name: value`, as written, by its place in `args`: what
    /// PowerShell gives a program for it, as it is (`--reporter=list,json` one argument, `$a,$b` not read).
    pub verbatim: Vec<(usize, String)>,
}

#[derive(Debug, Clone)]
pub enum Call {
    /// A name or path, as written
    Name(String),
    /// `& value`
    Amp(Expr),
    /// `. value`: run in this scope
    Dot(Expr),
}

#[derive(Debug, Clone)]
pub enum Arg {
    /// `-Name`, or `-Name:value`
    Param(String, Option<Expr>),
    Value(Expr),
}

#[derive(Debug, Clone)]
pub struct Redirect {
    pub op: String,
    pub target: Option<Expr>,
}

/// A function's, script's or block's parameters.
#[derive(Debug, Clone, Default)]
pub struct Params {
    pub list: Vec<Param>,
    /// `[CmdletBinding()]`, or `[Parameter()]` on one: an argument no parameter takes is refused
    pub advanced: bool,
    /// `[CmdletBinding(PositionalBinding = $false)]`: only a parameter with a Position is filled by place
    pub named_only: bool,
}

impl std::ops::Deref for Params {
    type Target = Vec<Param>;

    fn deref(&self) -> &Vec<Param> {
        &self.list
    }
}

impl Params {
    /// The parameters filled by place, in order: those with a Position when any has one, else all of them.
    pub fn places(&self) -> Vec<usize> {
        let mut places: Vec<usize> = (0..self.list.len()).filter(|i| !self.list[*i].switch && !self.list[*i].remaining).collect();
        if self.named_only || self.list.iter().any(|p| p.position.is_some()) {
            places.retain(|i| self.list[*i].position.is_some());
            places.sort_by_key(|i| self.list[*i].position);
        }
        places
    }

    /// The parameter `-name` names: by its name or another of its names, or the start of one that only it has.
    pub fn named(&self, name: &str) -> Option<usize> {
        let name = name.to_lowercase();
        let names = |p: &Param| std::iter::once(&p.name).chain(&p.aliases).map(|n| n.to_lowercase()).collect::<Vec<_>>();
        if let Some(whole) = self.list.iter().position(|p| names(p).contains(&name)) {
            return Some(whole);
        }
        let mut starts = (0..self.list.len()).filter(|i| names(&self.list[*i]).iter().any(|n| n.starts_with(&name)));
        starts.next().filter(|_| starts.next().is_none())
    }
}

/// An attribute that checks a parameter (`[ValidateSet('a', 'b')]`) or lets it be empty (`[AllowNull()]`).
#[derive(Debug, Clone)]
pub struct Check {
    /// Its name in small letters
    pub name: String,
    pub args: Vec<Expr>,
    /// Those given by name (`IgnoreCase = $false`), in small letters
    pub named: Vec<(String, Expr)>,
    /// What's in its parentheses, as written
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub switch: bool,
    pub default: Option<Expr>,
    /// Its type, as written (`int`, `string[]`, `System.Collections.Generic.List[string]`)
    pub ty: Option<String>,
    /// `[Parameter(ValueFromPipeline)]`: it takes each value piped to the function
    pub pipeline: bool,
    /// `[Parameter(Mandatory)]`
    pub mandatory: bool,
    /// `[Parameter(ValueFromRemainingArguments)]`: it takes every argument no other parameter does
    pub remaining: bool,
    /// `[Parameter(Position = 0)]`
    pub position: Option<i64>,
    /// `[Alias('n', 'other')]`
    pub aliases: Vec<String>,
    pub checks: Vec<Check>,
}

#[derive(Debug, Clone)]
pub enum StrPart {
    Text(String),
    Var(Var),
    Sub(Block),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Var {
    pub name: String,
    /// `env`, `global`, `script`, `local`, `using`, `variable`
    pub scope: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Int(i64),
    Float(f64),
    /// Text: `expandable` when in double quotes, with its parts
    Str { parts: Vec<StrPart>, expandable: bool },
    /// A command's bare word, its `$name` parts filled in
    Bare(Vec<StrPart>),
    Var(Var),
    /// `@name`
    Splat(String),
    /// `a, b`
    Array(Vec<Expr>),
    /// `@(...)`
    SubArray(Block),
    /// `$(...)`
    Sub(Block),
    /// `(...)`
    Paren(Box<Value>),
    Hash { entries: Vec<(Expr, Value)>, ordered: bool },
    ScriptBlock(Block),
    Member(Box<Expr>, String),
    Static(String, String),
    Invoke(Box<Expr>, String, Vec<Expr>),
    StaticInvoke(String, String, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Unary(String, Box<Expr>),
    /// `$i++` and the like: the operator after its value
    Postfix(Box<Expr>, String),
    Binary(Box<Expr>, String, Box<Expr>),
    Cast(String, Box<Expr>),
    Type(String),
    /// `a ? b : c`
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
}

const KEYWORDS: &[&str] = &[
    "if", "elseif", "else", "foreach", "for", "while", "do", "switch", "function", "filter", "param", "try", "catch",
    "finally", "throw", "return", "exit", "break", "continue", "trap", "class", "enum", "using", "begin", "process",
    "end", "clean", "data", "workflow", "configuration", "dynamicparam",
];

/// The operators written as `-name`, binary unless only unary.
pub const COMPARISON: &[&str] = &[
    "eq", "ne", "gt", "ge", "lt", "le", "like", "notlike", "match", "notmatch", "contains", "notcontains", "in",
    "notin", "replace", "split", "join", "is", "isnot", "as", "ieq", "ine", "igt", "ige", "ilt", "ile", "ilike",
    "inotlike", "imatch", "inotmatch", "ireplace", "isplit", "icontains", "inotcontains", "iin", "inotin", "ceq", "cne",
    "cgt", "cge", "clt", "cle", "clike", "cnotlike", "cmatch", "cnotmatch", "creplace", "csplit", "ccontains",
    "cnotcontains", "cin", "cnotin",
];
const BITWISE: &[&str] = &["band", "bor", "bxor", "shl", "shr"];
const LOGICAL: &[&str] = &["and", "or", "xor"];

const E: Mode = Mode::Expression;
const C: Mode = Mode::Command;

pub fn parse(source: &str) -> Result<Block, PsError> {
    let chars: Vec<char> = source.chars().collect();
    let newlines = ps_lexer::newlines(&chars);
    let comments = ps_lexer::Comments::default();
    let lx = Lexer::new(&chars, &newlines).keeping_comments(&comments);
    let mut p = P { lx, pos: lx.start(), cache: None, depth: 0 };
    let mut stmts = p.statements(None)?;
    // (Comments after the last statement)
    stmts.extend(p.comments_before(usize::MAX));
    Ok(Block { stmts })
}

/// The parser: it reads tokens, asking the lexer for each in the mode the place it's at needs.
struct P<'a> {
    lx: Lexer<'a>,
    pos: usize,
    /// The token last read ahead, and where and how it was read
    cache: Option<(usize, Mode, Token)>,
    /// How many blocks, values and arguments the place read is inside
    depth: usize,
}

type R<T> = Result<T, PsError>;

/// A token that is one plain word, its text.
fn plain(kind: &Tok) -> Option<&str> {
    if let Tok::Word(parts) = kind
        && let [Part::Text(text)] = parts.as_slice()
    {
        return Some(text);
    }
    None
}

/// Where a statement can end.
fn ends_statement(kind: &Tok) -> bool {
    matches!(kind, Tok::End | Tok::NewLine | Tok::Semi | Tok::RBrace | Tok::RParen)
}

impl<'a> P<'a> {
    fn peek(&mut self, mode: Mode) -> R<Token> {
        if let Some((pos, m, t)) = &self.cache
            && *pos == self.pos
            && *m == mode
        {
            return Ok(t.clone());
        }
        let t = self.lx.next(self.pos, mode)?;
        self.cache = Some((self.pos, mode, t.clone()));
        Ok(t)
    }

    fn take(&mut self, mode: Mode) -> R<Token> {
        let t = self.peek(mode)?;
        self.pos = t.end;
        Ok(t)
    }

    fn is(&mut self, mode: Mode, kind: &Tok) -> R<bool> {
        Ok(&self.peek(mode)?.kind == kind)
    }

    fn eat(&mut self, mode: Mode, kind: &Tok) -> R<bool> {
        let t = self.peek(mode)?;
        if &t.kind == kind {
            self.pos = t.end;
        }
        Ok(&t.kind == kind)
    }

    fn fail<T>(&self, message: impl Into<String>) -> R<T> {
        Err(PsError { line: self.lx.line(self.lx.skip(self.pos, E)), message: message.into() })
    }

    fn expect(&mut self, kind: Tok, text: &str) -> R<()> {
        if self.eat(E, &kind)? { Ok(()) } else { self.fail(format!("needs '{text}'")) }
    }

    /// Past new lines.
    fn lines(&mut self, mode: Mode) -> R<()> {
        while self.eat(mode, &Tok::NewLine)? {}
        Ok(())
    }

    /// Whether the next token is the word `word`, in any case.
    fn word_is(&mut self, word: &str) -> R<bool> {
        Ok(plain(&self.peek(E)?.kind).is_some_and(|w| w.eq_ignore_ascii_case(word)))
    }

    fn keyword(&mut self) -> R<Option<&'static str>> {
        let t = self.peek(E)?;
        Ok(plain(&t.kind).and_then(|w| KEYWORDS.iter().copied().find(|k| k.eq_ignore_ascii_case(w))))
    }

    /// Whether a number follows `t` with nothing between (`-5`).
    fn number_follows(&self, t: &Token) -> R<bool> {
        let n = self.lx.next(t.end, E)?;
        Ok(!n.space_before && matches!(n.kind, Tok::Number(_)))
    }

    /// Text's or a word's parts, with each `$(...)` read as statements.
    fn parts(&self, parts: Vec<Part>) -> R<Vec<StrPart>> {
        parts
            .into_iter()
            .map(|part| {
                Ok(match part {
                    Part::Text(text) => StrPart::Text(text),
                    Part::Var(v) => StrPart::Var(v),
                    Part::Sub { start, end } => {
                        let mut inner = P { lx: self.lx.bounded(end), pos: start, cache: None, depth: self.depth };
                        StrPart::Sub(Block { stmts: inner.statements(None)? })
                    }
                })
            })
            .collect()
    }

    fn statements(&mut self, end: Option<Tok>) -> R<Vec<S>> {
        self.deeper(|p| p.statements_in(end))
    }

    /// Reads nesting one level deeper, refusing text nested deeper than `ps_lexer::MOST_NESTED` (hostile text
    /// nested thousands deep overflowed the stack, which ends the whole program).
    fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        if self.depth >= ps_lexer::MOST_NESTED {
            return self.fail(format!("is nested more than {} deep", ps_lexer::MOST_NESTED));
        }
        self.depth += 1;
        let read = read(self);
        self.depth -= 1;
        read
    }

    fn statements_in(&mut self, end: Option<Tok>) -> R<Vec<S>> {
        let mut stmts = Vec::new();
        loop {
            loop {
                self.lines(E)?;
                if !self.eat(E, &Tok::Semi)? {
                    break;
                }
            }
            let t = self.peek(E)?;
            // (The comments before it, as statements of their own, so the translation keeps them in place)
            stmts.extend(self.comments_before(t.start));
            match (&t.kind, &end) {
                (Tok::End, None) => return Ok(stmts),
                (Tok::End, Some(e)) => {
                    let close = if *e == Tok::RBrace { '}' } else { ')' };
                    return self.fail(format!("needs '{close}' to close what it opened"));
                }
                (k, Some(e)) if k == e => return Ok(stmts),
                (Tok::RBrace | Tok::RParen, _) => return self.fail(format!("has a '{}' that closes nothing", self.lx.first_char(&t))),
                _ => {}
            }
            let line = self.lx.line(t.start);
            let kind = self.statement()?;
            // (A param block or a named block can have the next right after it, as in `{ param($n) $n * 2 }` and
            // `begin { } process { }`)
            let blocks = matches!(kind, K::Params(_) | K::Phase(..));
            stmts.push(S { kind, line });
            if blocks {
                continue;
            }
            let t = self.peek(E)?;
            if !ends_statement(&t.kind) {
                return self.fail(format!("has '{}' where the statement should end", self.lx.first_char(&t)));
            }
        }
    }

    /// The comments read before `pos`, as statements.
    fn comments_before(&self, pos: usize) -> Vec<S> {
        self.lx.take_comments_before(pos).into_iter().map(|(line, text)| S { kind: K::Comment(text), line }).collect()
    }

    fn braced(&mut self) -> R<Block> {
        self.lines(E)?;
        self.expect(Tok::LBrace, "{")?;
        let stmts = self.statements(Some(Tok::RBrace))?;
        self.take(E)?;
        Ok(Block { stmts })
    }

    /// `( chain )`
    fn paren_chain(&mut self) -> R<Chain> {
        self.expect(Tok::LParen, "(")?;
        self.lines(E)?;
        let chain = self.chain()?;
        self.lines(E)?;
        self.expect(Tok::RParen, ")")?;
        Ok(chain)
    }

    fn statement(&mut self) -> R<K> {
        let t = self.peek(E)?;
        // Attributes before a param block: [CmdletBinding()] says how it takes its arguments, others ([OutputType(...)])
        // nothing the translation needs
        if t.kind == Tok::LBracket && self.lx.attribute(t.start).is_some() {
            let save = self.pos;
            let (mut advanced, mut named_only) = (false, false);
            while let Some((text, end)) = self.lx.attribute(self.lx.skip(self.pos, E)) {
                let text = settings(&text);
                if text.starts_with("[cmdletbinding(") {
                    advanced = true;
                    named_only |= text.contains("positionalbinding=$false");
                }
                self.pos = end;
                self.lines(E)?;
            }
            if self.keyword()? == Some("param") {
                return Ok(match self.statement()? {
                    K::Params(mut params) => {
                        params.advanced |= advanced;
                        params.named_only |= named_only;
                        K::Params(params)
                    }
                    other => other,
                });
            }
            self.pos = save;
        }
        // (A loop's label: the loop is read, and named as not translated)
        if t.kind == Tok::Sym(":") {
            let n = self.lx.next(t.end, E)?;
            if !n.space_before && matches!(n.kind, Tok::Word(_) | Tok::Number(_)) {
                self.pos = n.end;
                self.lines(E)?;
                self.deeper(Self::statement)?;
                return Ok(K::Unsupported("loop labels (:name)".into()));
            }
        }
        let Some(keyword) = self.keyword()? else { return self.chain_or_assignment() };
        self.take(E)?;
        Ok(match keyword {
            "if" => {
                let mut clauses = vec![(self.paren_chain()?, self.braced()?)];
                let mut otherwise = None;
                loop {
                    let save = self.pos;
                    self.lines(E)?;
                    match self.keyword()? {
                        Some("elseif") => {
                            self.take(E)?;
                            clauses.push((self.paren_chain()?, self.braced()?));
                        }
                        Some("else") => {
                            self.take(E)?;
                            if self.keyword()? == Some("if") {
                                self.take(E)?;
                                clauses.push((self.paren_chain()?, self.braced()?));
                                continue;
                            }
                            otherwise = Some(self.braced()?);
                            break;
                        }
                        _ => {
                            self.pos = save;
                            break;
                        }
                    }
                }
                K::If { clauses, otherwise }
            }
            "foreach" => {
                self.expect(Tok::LParen, "(")?;
                let var = match self.primary()? {
                    Expr::Var(v) => v.name,
                    _ => return self.fail("needs a variable after foreach ("),
                };
                if !self.word_is("in")? {
                    return self.fail("needs 'in' in foreach");
                }
                self.take(E)?;
                self.lines(E)?;
                let items = self.chain()?;
                self.lines(E)?;
                self.expect(Tok::RParen, ")")?;
                K::Foreach { var, items, body: self.braced()? }
            }
            "for" => {
                self.expect(Tok::LParen, "(")?;
                let init = self.for_part(Tok::Semi, ";")?;
                let cond = self.for_part(Tok::Semi, ";")?;
                let step = self.for_part(Tok::RParen, ")")?;
                let cond = match cond.map(|s| s.kind) {
                    None => None,
                    Some(K::Chain(chain)) => Some(chain),
                    Some(_) => return self.fail("a for loop's condition is an assignment"),
                };
                K::For { init: init.map(Box::new), cond, step: step.map(Box::new), body: self.braced()? }
            }
            "while" => K::While { cond: self.paren_chain()?, body: self.braced()? },
            "do" => {
                let body = self.braced()?;
                self.lines(E)?;
                let until = if self.word_is("while")? {
                    false
                } else if self.word_is("until")? {
                    true
                } else {
                    return self.fail("needs while or until after do's block");
                };
                self.take(E)?;
                K::Do { body, cond: self.paren_chain()?, until }
            }
            "switch" => {
                let mut options = Vec::new();
                loop {
                    let t = self.peek(E)?;
                    match &t.kind {
                        Tok::Parameter { name, .. } | Tok::Op(name) => options.push(name.to_lowercase()),
                        _ => break,
                    }
                    self.pos = t.end;
                }
                let value = self.paren_chain()?;
                self.lines(E)?;
                self.expect(Tok::LBrace, "{")?;
                let mut cases = Vec::new();
                loop {
                    self.lines(E)?;
                    while self.eat(E, &Tok::Semi)? {
                        self.lines(E)?;
                    }
                    if self.eat(E, &Tok::RBrace)? {
                        break;
                    }
                    let t = self.peek(E)?;
                    let key = match t.kind {
                        Tok::Word(_) if self.word_is("default")? => {
                            self.pos = t.end;
                            None
                        }
                        Tok::LBrace => Some(Expr::ScriptBlock(self.braced()?)),
                        Tok::Word(parts) => {
                            self.pos = t.end;
                            Some(Expr::Bare(self.parts(parts)?))
                        }
                        _ => Some(self.unary()?),
                    };
                    let body = self.braced()?;
                    cases.push((key, body));
                }
                K::Switch { value, options, cases }
            }
            "function" | "filter" => {
                let t = self.peek(E)?;
                let name = if let Tok::Word(_) = t.kind {
                    self.pos = t.end;
                    self.lx.text(t.start, t.end)
                } else {
                    String::new()
                };
                let mut params = if self.eat(E, &Tok::LParen)? { self.params()? } else { Params::default() };
                let mut body = self.braced()?;
                // (Its param block, after any comments: comment-based help often comes first)
                if let Some(at) = body.stmts.iter().position(|s| !matches!(s.kind, K::Comment(_)))
                    && let K::Params(found) = &body.stmts[at].kind
                {
                    params = found.clone();
                    body.stmts.remove(at);
                }
                // (A filter is a function whose body runs for each value piped to it)
                if keyword == "filter" {
                    body = Block { stmts: vec![S { kind: K::Phase("process".into(), body), line: 0 }] };
                }
                K::Function { name, params, body }
            }
            "param" => {
                // (`param` can stand on a line of its own, its `(` on the next)
                self.lines(E)?;
                self.expect(Tok::LParen, "(")?;
                K::Params(self.params()?)
            }
            "try" => {
                let body = self.braced()?;
                let mut catch = None;
                let mut finally = None;
                let mut catches = 0;
                loop {
                    let save = self.pos;
                    self.lines(E)?;
                    match self.keyword()? {
                        Some("catch") => {
                            self.take(E)?;
                            loop {
                                let t = self.peek(E)?;
                                if t.kind != Tok::LBracket {
                                    break;
                                }
                                self.pos = self.lx.type_literal(t.start)?.1;
                                self.eat(E, &Tok::Comma)?;
                            }
                            let block = self.braced()?;
                            // (Each is read, so what follows is too)
                            catches += 1;
                            catch.get_or_insert(block);
                        }
                        Some("finally") => {
                            self.take(E)?;
                            finally = Some(self.braced()?);
                            break;
                        }
                        _ => {
                            self.pos = save;
                            break;
                        }
                    }
                }
                if catches > 1 {
                    return Ok(K::Unsupported("more than one catch block".into()));
                }
                K::Try { body, catch, finally }
            }
            "throw" => K::Throw(self.optional_chain()?),
            "return" => K::Return(self.optional_chain()?),
            "exit" => K::Exit(self.optional_chain()?),
            "break" | "continue" => {
                if matches!(self.peek(E)?.kind, Tok::Word(_)) {
                    self.take(E)?;
                    return Ok(K::Unsupported(format!("{keyword} to a label")));
                }
                if keyword == "break" { K::Break } else { K::Continue }
            }
            "begin" | "process" | "end" | "clean" => K::Phase(keyword.to_string(), self.braced()?),
            "trap" => {
                loop {
                    let t = self.peek(E)?;
                    if t.kind != Tok::LBracket {
                        break;
                    }
                    self.pos = self.lx.type_literal(t.start)?.1;
                }
                K::Trap(self.braced()?)
            }
            "class" => K::Class(self.class()?),
            other => {
                // (The rest of a class or the like is skipped as a block when it has one)
                loop {
                    let t = self.peek(C)?;
                    if matches!(t.kind, Tok::LBrace | Tok::NewLine | Tok::End) {
                        break;
                    }
                    self.pos = t.end;
                }
                // (Its body is skipped by its braces, not read as statements: a class's methods aren't)
                if self.is(C, &Tok::LBrace)? {
                    let mut depth = 0usize;
                    loop {
                        let t = self.take(C)?;
                        match t.kind {
                            Tok::LBrace | Tok::AtBrace => depth += 1,
                            Tok::RBrace => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            Tok::End => return self.fail("needs '}' to close what it opened"),
                            _ => {}
                        }
                    }
                }
                K::Unsupported(format!("'{other}'"))
            }
        })
    }

    /// A class after `class`: its name, then its properties and methods in braces.
    fn class(&mut self) -> R<Class> {
        let t = self.take(C)?;
        let Some(name) = plain(&t.kind).map(str::to_string) else { return self.fail("needs the class's name") };
        // (A base class, `: Base`, makes its objects another's)
        let mut instance = false;
        loop {
            let t = self.peek(C)?;
            match t.kind {
                Tok::LBrace => break,
                Tok::End => return self.fail("needs '{'"),
                Tok::NewLine => {}
                _ => instance = true,
            }
            self.pos = t.end;
        }
        self.take(C)?;
        let (mut props, mut methods) = (Vec::new(), Vec::new());
        loop {
            loop {
                self.lines(E)?;
                if !self.eat(E, &Tok::Semi)? {
                    break;
                }
            }
            let t = self.peek(E)?;
            // (A comment in a class's body isn't kept)
            let _ = self.comments_before(t.start);
            match t.kind {
                Tok::RBrace => {
                    self.pos = t.end;
                    break;
                }
                Tok::End => return self.fail("needs '}' to close the class"),
                _ => {}
            }
            let (mut is_static, mut ty) = (false, None);
            loop {
                let t = self.peek(E)?;
                if t.kind == Tok::LBracket {
                    if let Some((_, end)) = self.lx.attribute(t.start) {
                        self.pos = end;
                    } else {
                        let (text, end) = self.lx.type_literal(t.start)?;
                        ty = Some(text);
                        self.pos = end;
                    }
                    self.lines(E)?;
                } else if self.word_is("static")? {
                    is_static = true;
                    self.take(E)?;
                } else if self.word_is("hidden")? {
                    self.take(E)?;
                } else {
                    break;
                }
            }
            instance |= !is_static;
            let t = self.peek(E)?;
            match &t.kind {
                Tok::Variable(v) => {
                    self.pos = t.end;
                    let default = if self.eat(E, &Tok::Sym("="))? {
                        self.lines(E)?;
                        Some(self.expr()?)
                    } else {
                        None
                    };
                    props.push(ClassProp { name: v.name.clone(), ty, default });
                }
                kind => {
                    let Some(method) = plain(kind).map(str::to_string) else { return self.fail("needs a property or method in the class") };
                    self.pos = t.end;
                    self.expect(Tok::LParen, "(")?;
                    let params = self.params()?;
                    let body = self.braced()?;
                    methods.push(ClassMethod { name: method, ty, params, body });
                }
            }
        }
        Ok(Class { name, props, methods, instance })
    }

    /// A part of a `for (init; cond; step)`, up to `end`.
    fn for_part(&mut self, end: Tok, text: &str) -> R<Option<S>> {
        self.lines(E)?;
        if self.eat(E, &end)? {
            return Ok(None);
        }
        let start = self.peek(E)?.start;
        let line = self.lx.line(start);
        let kind = self.chain_or_assignment()?;
        self.lines(E)?;
        self.expect(end, text)?;
        Ok(Some(S { kind, line }))
    }

    fn optional_chain(&mut self) -> R<Option<Chain>> {
        if ends_statement(&self.peek(E)?.kind) { Ok(None) } else { self.chain().map(Some) }
    }

    /// An attribute from `start` to `end` with what's in its parentheses read.
    fn check(&mut self, start: usize, end: usize) -> R<Check> {
        let mut open = start;
        while self.lx.at(open) != Some('(') {
            open += 1;
        }
        let name = self.lx.text(start + 1, open).trim().to_lowercase();
        let close = (open..end).rev().find(|i| self.lx.at(*i) == Some(')')).unwrap_or(end);
        let mut check = Check { name, args: Vec::new(), named: Vec::new(), text: self.lx.text(open + 1, close) };
        self.pos = open + 1;
        loop {
            self.lines(E)?;
            if self.eat(E, &Tok::RParen)? {
                return Ok(check);
            }
            // (`Name = value`)
            let from = self.lx.skip(self.pos, E);
            let mut to = from;
            while self.lx.at(to).is_some_and(char::is_alphanumeric) {
                to += 1;
            }
            let mut equals = to;
            while self.lx.at(equals) == Some(' ') {
                equals += 1;
            }
            if to > from && self.lx.at(equals) == Some('=') {
                self.pos = equals + 1;
                let value = self.arg_expr()?;
                check.named.push((self.lx.text(from, to).to_lowercase(), value));
            } else {
                let value = self.arg_expr()?;
                check.args.push(value);
            }
            self.lines(E)?;
            if !self.eat(E, &Tok::Comma)? && !self.is(E, &Tok::RParen)? {
                return self.fail("needs ',' or ')' in an attribute");
            }
        }
    }

    /// Parameters up to `)`: `[attributes] [type] $name = default`, by commas.
    fn params(&mut self) -> R<Params> {
        let mut params = Vec::new();
        let mut advanced = false;
        loop {
            self.lines(E)?;
            if self.eat(E, &Tok::RParen)? {
                return Ok(Params { list: params, advanced, named_only: false });
            }
            let mut switch = false;
            let mut param_ty = None;
            let (mut pipeline, mut mandatory, mut remaining) = (false, false, false);
            let (mut position, mut aliases, mut checks) = (None, Vec::new(), Vec::new());
            loop {
                let t = self.peek(E)?;
                if t.kind != Tok::LBracket {
                    break;
                }
                if let Some((text, end)) = self.lx.attribute(t.start) {
                    let text = settings(&text);
                    if text.starts_with("[parameter(") {
                        let on = |name: &str| text.contains(name) && !text.contains(&format!("{name}=$false"));
                        advanced = true;
                        pipeline |= on("valuefrompipeline");
                        mandatory |= on("mandatory");
                        remaining |= on("valuefromremainingarguments");
                        if let Some((_, at)) = text.split_once("position=") {
                            position = position.or(at.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect::<String>().parse().ok());
                        }
                    } else if text.starts_with("[alias(") || text.starts_with("[validate") || text.starts_with("[allow") {
                        let check = self.check(t.start, end)?;
                        if check.name == "alias" {
                            aliases.extend(check.args.iter().flat_map(literal_texts));
                        } else {
                            checks.push(check);
                        }
                    }
                    self.pos = end;
                    self.lines(E)?;
                    continue;
                }
                let (ty, end) = self.lx.type_literal(t.start)?;
                self.pos = end;
                if ty.eq_ignore_ascii_case("switch") || ty.eq_ignore_ascii_case("System.Management.Automation.SwitchParameter") {
                    switch = true;
                }
                param_ty = Some(ty);
                self.lines(E)?;
            }
            let name = match self.primary()? {
                Expr::Var(v) => v.name,
                _ => return self.fail("needs a parameter's $name"),
            };
            let default = if self.eat(E, &Tok::Sym("="))? {
                self.lines(E)?;
                Some(self.arg_expr()?)
            } else {
                None
            };
            params.push(Param { name, switch, default, ty: param_ty, pipeline, mandatory, remaining, position, aliases, checks });
            self.lines(E)?;
            if !self.eat(E, &Tok::Comma)? && !self.is(E, &Tok::RParen)? {
                return self.fail("needs ',' or ')' between parameters");
            }
        }
    }

    fn chain_or_assignment(&mut self) -> R<K> {
        let chain = self.chain()?;
        let t = self.peek(E)?;
        let op = match t.kind {
            Tok::Sym(op @ ("=" | "+=" | "-=" | "*=" | "/=" | "%=" | "??=")) => op,
            _ => return Ok(K::Chain(chain)),
        };
        let target = match chain {
            Chain { first: Pipeline { elements }, rest } if rest.is_empty() && elements.len() == 1 => match elements.into_iter().next() {
                Some(Element::Expr(expr, redirects)) if redirects.is_empty() => expr,
                _ => return self.fail("can only assign to a variable, a property or an index"),
            },
            _ => return self.fail("can only assign to a variable, a property or an index"),
        };
        self.pos = t.end;
        self.lines(E)?;
        let value = self.value()?;
        Ok(K::Assign { target, op: op.to_string(), value: Box::new(value) })
    }

    /// What an assignment takes: a statement such as `if` used as a value, or a pipeline (itself maybe assigning).
    fn value(&mut self) -> R<Value> {
        let start = self.peek(E)?.start;
        let line = self.lx.line(start);
        if let Some(k) = self.keyword()?
            && matches!(k, "if" | "foreach" | "switch" | "for" | "while" | "do" | "try")
        {
            return Ok(Value::Stmt(S { kind: self.statement()?, line }));
        }
        match self.chain_or_assignment()? {
            K::Chain(chain) => Ok(Value::Chain(chain)),
            other => Ok(Value::Stmt(S { kind: other, line })),
        }
    }

    fn chain(&mut self) -> R<Chain> {
        let first = self.pipeline()?;
        let mut rest = Vec::new();
        loop {
            let and = match self.peek(E)?.kind {
                Tok::AndAnd => true,
                Tok::OrOr => false,
                _ => return Ok(Chain { first, rest }),
            };
            self.take(E)?;
            self.lines(E)?;
            rest.push((and, self.pipeline()?));
        }
    }

    fn pipeline(&mut self) -> R<Pipeline> {
        let mut elements = vec![self.element()?];
        while self.eat(E, &Tok::Pipe)? {
            self.lines(E)?;
            elements.push(self.element()?);
        }
        Ok(Pipeline { elements })
    }

    /// Whether a pipeline's element starting with `t` is an expression rather than a command.
    fn starts_expression(&self, t: &Token) -> R<bool> {
        Ok(match &t.kind {
            Tok::Variable(_)
            | Tok::DollarParen
            | Tok::Unknown('$')
            | Tok::Str { .. }
            | Tok::LParen
            | Tok::AtParen
            | Tok::AtBrace
            | Tok::Splat(_)
            | Tok::LBracket
            | Tok::LBrace
            | Tok::Sym("!")
            | Tok::Comma => true,
            Tok::Number(text) => number(text).is_some(),
            // (`-$x` and `-(...)`: a value made negative)
            Tok::Sym("-") => {
                let n = self.lx.next(t.end, E)?;
                !n.space_before && matches!(n.kind, Tok::Number(_) | Tok::Variable(_) | Tok::LParen | Tok::DollarParen)
            }
            // (`++$i` and `--$i`: the variable counted, as `$i++` does)
            Tok::Sym("++" | "--") => {
                let n = self.lx.next(t.end, E)?;
                !n.space_before && matches!(n.kind, Tok::Variable(_))
            }
            Tok::Op(op) => matches!(op.as_str(), "not" | "bnot" | "split" | "join"),
            _ => false,
        })
    }

    fn element(&mut self) -> R<Element> {
        let t = self.peek(E)?;
        if self.starts_expression(&t)? {
            let expr = self.expr()?;
            let redirects = self.redirects()?;
            return Ok(Element::Expr(expr, redirects));
        }
        Ok(Element::Command(self.command()?))
    }

    fn redirects(&mut self) -> R<Vec<Redirect>> {
        let mut found = Vec::new();
        loop {
            let t = self.peek(E)?;
            match t.kind {
                Tok::Redirect(op) => {
                    self.pos = t.end;
                    found.push(self.redirect(op)?);
                }
                Tok::Unknown('<') => return self.fail("has '<', which PowerShell keeps for later"),
                _ => return Ok(found),
            }
        }
    }

    /// A redirection's target, its operator read.
    fn redirect(&mut self, op: &str) -> R<Redirect> {
        let target = if ps_lexer::MERGES.contains(&op) { None } else { Some(self.argument_value()?) };
        Ok(Redirect { op: op.into(), target })
    }

    fn command(&mut self) -> R<Command> {
        let t = self.peek(E)?;
        let call = match t.kind {
            Tok::Amp => {
                self.pos = t.end;
                Call::Amp(self.argument_value()?)
            }
            Tok::Dot if self.lx.next(t.end, C).is_ok_and(|n| n.space_before && !matches!(n.kind, Tok::NewLine | Tok::End)) => {
                self.pos = t.end;
                Call::Dot(self.argument_value()?)
            }
            _ => {
                self.pos = t.start;
                let n = self.peek(C)?;
                match n.kind {
                    Tok::Word(_) | Tok::ParamWord(_) | Tok::Parameter { .. } => {
                        self.pos = n.end;
                        Call::Name(self.lx.text(n.start, n.end))
                    }
                    Tok::End => return self.fail("needs a command"),
                    _ => return self.fail(format!("has '{}' where a command should be", self.lx.first_char(&n))),
                }
            }
        };
        let mut args = Vec::new();
        let mut redirects = Vec::new();
        let mut verbatim = Vec::new();
        loop {
            let t = self.peek(C)?;
            match t.kind {
                Tok::Redirect(op) => {
                    self.pos = t.end;
                    redirects.push(self.redirect(op)?);
                }
                Tok::Unknown('<') => return self.fail("has '<', which PowerShell keeps for later"),
                Tok::End | Tok::NewLine | Tok::Semi | Tok::RParen | Tok::RBrace | Tok::Pipe | Tok::OrOr | Tok::AndAnd => break,
                Tok::Parameter { name, colon } => {
                    self.pos = t.end;
                    let apart = colon && self.peek(C)?.space_before;
                    let value = if colon { Some(self.argument()?) } else { None };
                    // (`-name: value` is two arguments to a program, where `-name:value` is one)
                    let written = self.lx.text(t.start, self.pos);
                    if apart && !written.contains(['$', '"', '\'', '`', '(', '@', '{', '[', '\n', ',']) {
                        verbatim.push((args.len(), written));
                    }
                    args.push(Arg::Param(name, value));
                }
                // (-name=value and the like: a word, not a parameter)
                Tok::ParamWord(parts) => {
                    self.pos = t.end;
                    args.push(Arg::Value(Expr::Bare(self.parts(parts)?)));
                }
                _ => {
                    let value = self.argument()?;
                    if matches!(value, Expr::Array(_)) {
                        verbatim.push((args.len(), self.lx.text(t.start, self.pos)));
                    }
                    args.push(Arg::Value(value));
                }
            }
        }
        Ok(Command { call, args, redirects, verbatim })
    }

    /// A comma right after what came before, joining a command's argument into a list.
    fn comma_next(&mut self) -> R<bool> {
        let t = self.peek(C)?;
        Ok(t.kind == Tok::Comma && !t.space_before)
    }

    /// A command's argument: a value, or values joined by commas into a list.
    fn argument(&mut self) -> R<Expr> {
        let first = self.argument_value()?;
        if !self.comma_next()? {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.comma_next()? {
            self.take(C)?;
            self.lines(C)?;
            items.push(self.argument_value()?);
        }
        Ok(Expr::Array(items))
    }

    fn argument_value(&mut self) -> R<Expr> {
        self.deeper(Self::argument_value_in)
    }

    fn argument_value_in(&mut self) -> R<Expr> {
        let t = self.peek(C)?;
        match t.kind {
            Tok::Splat(name) => {
                self.pos = t.end;
                Ok(Expr::Splat(name))
            }
            Tok::Variable(_) | Tok::DollarParen | Tok::Unknown('$') | Tok::Str { .. } | Tok::LParen | Tok::AtParen | Tok::AtBrace | Tok::LBrace => {
                self.pos = t.start;
                let value = self.postfix()?;
                // (A value followed straight by more text is one word: "$a"b)
                if !matches!(value, Expr::ScriptBlock(_) | Expr::Hash { .. }) {
                    let n = self.peek(C)?;
                    let ends = matches!(
                        n.kind,
                        Tok::End | Tok::NewLine | Tok::Semi | Tok::Pipe | Tok::OrOr | Tok::AndAnd | Tok::Amp | Tok::RParen | Tok::RBrace | Tok::Comma | Tok::Redirect(_) | Tok::Unknown('<')
                    );
                    if !n.space_before && !ends {
                        let (more, end) = self.lx.word_parts(self.pos)?;
                        self.pos = end;
                        let mut parts = to_parts(value);
                        parts.extend(self.parts(more)?);
                        return Ok(Expr::Bare(parts));
                    }
                }
                Ok(value)
            }
            Tok::LBracket => {
                self.pos = t.start;
                self.postfix()
            }
            _ => {
                let (parts, end) = self.lx.word_parts(t.start)?;
                self.pos = end;
                if let [Part::Text(text)] = parts.as_slice()
                    && let Some(n) = number(text)
                {
                    return Ok(n);
                }
                Ok(Expr::Bare(self.parts(parts)?))
            }
        }
    }

    // Expressions, from the loosest binding

    /// An expression: `a ? b : c` and `a ?? b` around the rest.
    pub fn expr(&mut self) -> R<Expr> {
        let cond = self.coalesce()?;
        if self.eat(E, &Tok::Sym("?"))? {
            self.lines(E)?;
            let yes = self.coalesce()?;
            self.lines(E)?;
            self.expect(Tok::Sym(":"), ":")?;
            self.lines(E)?;
            let no = self.expr()?;
            return Ok(Expr::Ternary(Box::new(cond), Box::new(yes), Box::new(no)));
        }
        Ok(cond)
    }

    fn coalesce(&mut self) -> R<Expr> {
        let mut left = self.logical()?;
        while self.eat(E, &Tok::Sym("??"))? {
            self.lines(E)?;
            let right = self.logical()?;
            left = Expr::Binary(Box::new(left), "??".into(), Box::new(right));
        }
        Ok(left)
    }

    /// A `-name` operator from `ops` next, taken.
    fn dash_op(&mut self, ops: &[&str]) -> R<Option<String>> {
        let t = self.peek(E)?;
        match t.kind {
            Tok::Op(op) if ops.contains(&op.as_str()) => {
                self.pos = t.end;
                Ok(Some(op))
            }
            _ => Ok(None),
        }
    }

    /// Operators from `ops` between operands read by `operand`, left to right.
    fn dash_level(&mut self, ops: &[&str], operand: fn(&mut Self) -> R<Expr>) -> R<Expr> {
        let mut left = operand(self)?;
        while let Some(op) = self.dash_op(ops)? {
            self.lines(E)?;
            let right = operand(self)?;
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
        Ok(left)
    }

    fn logical(&mut self) -> R<Expr> {
        self.dash_level(LOGICAL, Self::comparison)
    }

    fn comparison(&mut self) -> R<Expr> {
        self.dash_level(COMPARISON, Self::bitwise)
    }

    fn bitwise(&mut self) -> R<Expr> {
        self.dash_level(BITWISE, Self::additive)
    }

    /// Symbol operators from `ops` between operands read by `operand`, left to right.
    fn sym_level(&mut self, ops: &[&str], operand: fn(&mut Self) -> R<Expr>) -> R<Expr> {
        let mut left = operand(self)?;
        loop {
            let t = self.peek(E)?;
            let op = match t.kind {
                Tok::Sym(op) if ops.contains(&op) => op,
                _ => return Ok(left),
            };
            self.pos = t.end;
            self.lines(E)?;
            let right = operand(self)?;
            left = Expr::Binary(Box::new(left), op.into(), Box::new(right));
        }
    }

    fn additive(&mut self) -> R<Expr> {
        self.sym_level(&["+", "-"], Self::multiplicative)
    }

    fn multiplicative(&mut self) -> R<Expr> {
        self.sym_level(&["*", "/", "%"], Self::format)
    }

    fn format(&mut self) -> R<Expr> {
        self.dash_level(&["f"], Self::range)
    }

    fn range(&mut self) -> R<Expr> {
        let left = self.comma()?;
        if self.eat(E, &Tok::DotDot)? {
            let right = self.comma()?;
            return Ok(Expr::Binary(Box::new(left), "..".into(), Box::new(right)));
        }
        Ok(left)
    }

    fn comma(&mut self) -> R<Expr> {
        let first = self.unary()?;
        if !self.is(E, &Tok::Comma)? {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.eat(E, &Tok::Comma)? {
            self.lines(E)?;
            items.push(self.unary()?);
        }
        Ok(Expr::Array(items))
    }

    fn unary(&mut self) -> R<Expr> {
        self.deeper(Self::unary_in)
    }

    fn unary_in(&mut self) -> R<Expr> {
        let t = self.peek(E)?;
        match &t.kind {
            Tok::Sym("!") => {
                self.pos = t.end;
                Ok(Expr::Unary("not".into(), Box::new(self.unary()?)))
            }
            Tok::Op(op) if matches!(op.as_str(), "not" | "bnot" | "split" | "join") => {
                self.pos = t.end;
                Ok(Expr::Unary(op.clone(), Box::new(self.unary()?)))
            }
            Tok::Comma => {
                self.pos = t.end;
                Ok(Expr::Array(vec![self.unary()?]))
            }
            Tok::Sym(op @ ("++" | "--")) => {
                self.pos = t.end;
                Ok(Expr::Unary(op.to_string(), Box::new(self.unary()?)))
            }
            Tok::Sym("-") if self.number_follows(&t)? => self.postfix(),
            Tok::Sym("-") => {
                self.pos = t.end;
                Ok(Expr::Unary("-".into(), Box::new(self.unary()?)))
            }
            // (`-word` that isn't a unary operator: a minus before the word)
            Tok::Op(_) | Tok::Parameter { .. } => {
                self.pos = t.start + 1;
                Ok(Expr::Unary("-".into(), Box::new(self.unary()?)))
            }
            Tok::LBracket => {
                let n = self.lx.next(t.end, E)?;
                if n.kind == Tok::RBracket && !n.space_before {
                    return self.postfix();
                }
                let save = self.pos;
                let (ty, end) = self.lx.type_literal(t.start)?;
                self.pos = end;
                // ([ordered]@{ }: a map that keeps its keys in order)
                if ty.eq_ignore_ascii_case("ordered") && self.eat(E, &Tok::AtBrace)? {
                    return self.hash(true);
                }
                let n = self.peek(E)?;
                // (A type's static member, or its own: `[int]::MaxValue`, `[string].Name`)
                if matches!(n.kind, Tok::ColonColon | Tok::Dot) && !n.space_before {
                    self.pos = save;
                    return self.postfix();
                }
                if self.starts_value(&n) {
                    return Ok(Expr::Cast(ty, Box::new(self.unary()?)));
                }
                Ok(Expr::Type(ty))
            }
            _ => self.postfix(),
        }
    }

    /// Whether `t` starts a value a cast applies to (`[int]$x`, `[string](...)`).
    fn starts_value(&self, t: &Token) -> bool {
        match &t.kind {
            Tok::Number(text) => text.starts_with(|c: char| c.is_ascii_digit()),
            // (Only a unary operator starts a value: `[int] -and $x` is a type and an operator, 2026-12-10: `-is [int]
            // -and ...` couldn't be read)
            Tok::Op(op) => matches!(op.as_str(), "not" | "bnot" | "split" | "join"),
            // (`[int]!$x`: a cast of a negation)
            Tok::Sym("!") => !t.space_before,
            // (`[Predicate[string]] { ... }`: a block cast to a delegate)
            Tok::LBrace => true,
            kind => matches!(
                kind,
                Tok::Variable(_)
                    | Tok::DollarParen
                    | Tok::Unknown('$')
                    | Tok::LParen
                    | Tok::AtParen
                    | Tok::AtBrace
                    | Tok::Splat(_)
                    | Tok::Str { .. }
                    | Tok::LBracket
                    | Tok::Sym("-" | "--" | "-=")
                    | Tok::Parameter { .. }
            ),
        }
    }

    fn postfix(&mut self) -> R<Expr> {
        let mut expr = self.primary()?;
        loop {
            let t = self.peek(E)?;
            if t.space_before {
                // (`$x ++` ending its statement steps the variable, as `$x++` does)
                if matches!(t.kind, Tok::Sym("++" | "--"))
                    && matches!(expr, Expr::Var(_) | Expr::Member(..) | Expr::Index(..) | Expr::Static(..))
                    && ends_statement(&self.lx.next(t.end, E)?.kind)
                {
                    self.pos = t.end;
                    let Tok::Sym(op) = t.kind else { unreachable!("matched above") };
                    return Ok(Expr::Postfix(Box::new(expr), op.into()));
                }
                return Ok(expr);
            }
            match t.kind {
                // (`$r.204`: a member named by digits, which the lexer read as a number)
                Tok::Number(ref text) if text.len() > 1 && text.starts_with('.') && text[1..].chars().all(|c| c.is_ascii_digit()) => {
                    self.pos = t.end;
                    expr = Expr::Member(Box::new(expr), text[1..].to_string());
                }
                Tok::Dot | Tok::QDot => {
                    let Some(member) = self.lx.member(t.end)? else { return Ok(expr) };
                    let name = match member.kind {
                        Tok::Word(_) => Some(self.lx.text(member.start, member.end)),
                        Tok::Str { parts, .. } if parts.iter().all(|p| matches!(p, Part::Text(_))) => {
                            Some(parts.into_iter().map(|p| if let Part::Text(t) = p { t } else { String::new() }).collect())
                        }
                        // (A member named by a value, `$obj."$key"` or `$obj.$key`, is read as an index)
                        Tok::Str { parts, expandable } => {
                            self.pos = member.end;
                            expr = Expr::Index(Box::new(expr), Box::new(Expr::Str { parts: self.parts(parts)?, expandable }));
                            None
                        }
                        Tok::Variable(v) => {
                            self.pos = member.end;
                            expr = Expr::Index(Box::new(expr), Box::new(Expr::Var(v)));
                            None
                        }
                        _ => {
                            self.pos = t.end;
                            return self.fail("a member named by a value isn't translated");
                        }
                    };
                    let Some(name) = name else {
                        let n = self.peek(E)?;
                        if n.kind == Tok::LParen && !n.space_before {
                            return self.fail("a method named by a value isn't translated");
                        }
                        continue;
                    };
                    self.pos = member.end;
                    let n = self.peek(E)?;
                    if n.kind == Tok::LParen && !n.space_before {
                        self.pos = n.end;
                        let args = self.call_args()?;
                        expr = Expr::Invoke(Box::new(expr), name, args);
                    } else if n.kind == Tok::LBrace && !n.space_before {
                        // (A method given a block with no parentheses: `.Where{ ... }`, `.ForEach{ ... }`)
                        let block = self.braced()?;
                        expr = Expr::Invoke(Box::new(expr), name, vec![Expr::ScriptBlock(block)]);
                    } else {
                        expr = Expr::Member(Box::new(expr), name);
                    }
                }
                Tok::ColonColon => {
                    self.pos = t.end;
                    let ty = match &expr {
                        Expr::Type(t) => t.clone(),
                        _ => return self.fail("has '::' after something that isn't a type"),
                    };
                    let (name, end) = self.lx.ident_run(t.end);
                    self.pos = end;
                    let n = self.peek(E)?;
                    if n.kind == Tok::LParen && !n.space_before {
                        self.pos = n.end;
                        let args = self.call_args()?;
                        expr = Expr::StaticInvoke(ty, name, args);
                    } else {
                        expr = Expr::Static(ty, name);
                    }
                }
                Tok::LBracket if !matches!(expr, Expr::Type(_)) => {
                    self.pos = t.end;
                    self.lines(E)?;
                    let index = self.expr()?;
                    self.lines(E)?;
                    self.expect(Tok::RBracket, "]")?;
                    expr = Expr::Index(Box::new(expr), Box::new(index));
                }
                Tok::Sym(op @ ("++" | "--")) if matches!(expr, Expr::Var(_) | Expr::Member(..) | Expr::Index(..) | Expr::Static(..)) => {
                    self.pos = t.end;
                    expr = Expr::Postfix(Box::new(expr), op.into());
                }
                _ => return Ok(expr),
            }
        }
    }

    /// A method's arguments up to `)`.
    fn call_args(&mut self) -> R<Vec<Expr>> {
        let mut args = Vec::new();
        loop {
            self.lines(E)?;
            if self.eat(E, &Tok::RParen)? {
                return Ok(args);
            }
            args.push(self.arg_expr()?);
            self.lines(E)?;
            if !self.eat(E, &Tok::Comma)? && !self.is(E, &Tok::RParen)? {
                return self.fail("needs ',' or ')' between a method's arguments");
            }
        }
    }

    /// An expression with no top-level commas (a method's argument).
    fn arg_expr(&mut self) -> R<Expr> {
        self.dash_level(LOGICAL, Self::arg_comparison)
    }

    fn arg_comparison(&mut self) -> R<Expr> {
        self.dash_level(COMPARISON, Self::arg_bitwise)
    }

    fn arg_bitwise(&mut self) -> R<Expr> {
        self.dash_level(BITWISE, Self::arg_additive)
    }

    fn arg_additive(&mut self) -> R<Expr> {
        let mut left = self.unary()?;
        loop {
            let t = self.peek(E)?;
            let op = match &t.kind {
                Tok::Sym(op @ ("+" | "*" | "/" | "%" | "-")) => op.to_string(),
                Tok::Op(op) if op == "f" => "f".into(),
                _ => return Ok(left),
            };
            self.pos = t.end;
            self.lines(E)?;
            let right = self.unary()?;
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
    }

    fn primary(&mut self) -> R<Expr> {
        let t = self.peek(E)?;
        match t.kind {
            Tok::End => self.fail("needs a value"),
            Tok::Variable(v) => {
                self.pos = t.end;
                Ok(Expr::Var(v))
            }
            Tok::Unknown('$') => self.fail("has '$' without a name"),
            Tok::DollarParen => {
                self.pos = t.end;
                let stmts = self.statements(Some(Tok::RParen))?;
                self.take(E)?;
                Ok(Expr::Sub(Block { stmts }))
            }
            Tok::AtParen => {
                self.pos = t.end;
                let stmts = self.statements(Some(Tok::RParen))?;
                self.take(E)?;
                Ok(Expr::SubArray(Block { stmts }))
            }
            Tok::Str { parts, expandable } => {
                self.pos = t.end;
                Ok(Expr::Str { parts: self.parts(parts)?, expandable })
            }
            Tok::AtBrace => {
                self.pos = t.end;
                self.hash(false)
            }
            Tok::Splat(name) => {
                self.pos = t.end;
                Ok(Expr::Splat(name))
            }
            Tok::LParen => {
                self.pos = t.end;
                self.lines(E)?;
                let value = self.value()?;
                self.lines(E)?;
                self.expect(Tok::RParen, ")")?;
                Ok(Expr::Paren(Box::new(value)))
            }
            Tok::LBrace => Ok(Expr::ScriptBlock(self.braced()?)),
            Tok::LBracket => {
                let (ty, end) = self.lx.type_literal(t.start)?;
                self.pos = end;
                let n = self.peek(E)?;
                if n.kind == Tok::ColonColon && !n.space_before {
                    return Ok(Expr::Type(ty));
                }
                if self.starts_value(&n) {
                    return Ok(Expr::Cast(ty, Box::new(self.unary()?)));
                }
                Ok(Expr::Type(ty))
            }
            Tok::Number(text) => {
                self.pos = t.end;
                match number(&text) {
                    Some(n) => Ok(n),
                    None => self.fail(format!("can't read '{text}' as a number")),
                }
            }
            Tok::Sym("-") if self.number_follows(&t)? => {
                let n = self.lx.next(t.end, E)?;
                self.pos = n.end;
                let Tok::Number(text) = n.kind else { unreachable!("a number follows") };
                let text = format!("-{text}");
                match number(&text) {
                    Some(n) => Ok(n),
                    None => self.fail(format!("can't read '{text}' as a number")),
                }
            }
            // A bare word as a value (a hash key or a switch case): its text
            Tok::Word(parts) => {
                self.pos = t.end;
                Ok(Expr::Bare(self.parts(parts)?))
            }
            _ => self.fail(format!("has '{}' where a value should be", self.lx.first_char(&t))),
        }
    }

    /// `@{ key = value; ... }`, the `@{` read.
    fn hash(&mut self, ordered: bool) -> R<Expr> {
        let mut entries = Vec::new();
        loop {
            self.lines(E)?;
            while self.eat(E, &Tok::Semi)? {
                self.lines(E)?;
            }
            if self.eat(E, &Tok::RBrace)? {
                return Ok(Expr::Hash { entries, ordered });
            }
            let t = self.peek(E)?;
            let key = match &t.kind {
                Tok::Str { .. } => self.primary()?,
                Tok::Variable(_) | Tok::DollarParen | Tok::Unknown('$') | Tok::LParen => self.unary()?,
                Tok::Number(text) if text.starts_with(|c: char| c.is_ascii_digit()) => self.primary()?,
                _ => {
                    let (name, end) = self.lx.key(t.start);
                    if end == t.start {
                        return self.fail("needs a key in @{ }");
                    }
                    self.pos = end;
                    Expr::Bare(vec![StrPart::Text(name)])
                }
            };
            self.expect(Tok::Sym("="), "=")?;
            self.lines(E)?;
            let value = self.value()?;
            entries.push((key, value));
            if !matches!(self.peek(E)?.kind, Tok::Semi | Tok::NewLine | Tok::RBrace) {
                return self.fail("needs ';', a new line or '}' after a value in @{ }");
            }
        }
    }
}

/// A value as a word's parts.
/// An attribute's text in small letters without its spaces or its quoted text, to find its settings in.
fn settings(text: &str) -> String {
    let mut found = String::new();
    let mut quote = None;
    for c in text.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c.is_whitespace() => {}
            None => found.extend(c.to_lowercase()),
        }
    }
    found
}

/// The texts an attribute's argument gives: one, or a list's.
fn literal_texts(expr: &Expr) -> Vec<String> {
    match expr {
        Expr::Str { parts, .. } | Expr::Bare(parts) => vec![parts.iter().map(|p| if let StrPart::Text(t) = p { t.as_str() } else { "" }).collect()],
        Expr::Array(items) => items.iter().flat_map(literal_texts).collect(),
        _ => Vec::new(),
    }
}

fn to_parts(expr: Expr) -> Vec<StrPart> {
    match expr {
        Expr::Str { parts, .. } | Expr::Bare(parts) => parts,
        Expr::Var(v) => vec![StrPart::Var(v)],
        Expr::Sub(b) => vec![StrPart::Sub(b)],
        other => vec![StrPart::Sub(Block {
            stmts: vec![S {
                kind: K::Chain(Chain { first: Pipeline { elements: vec![Element::Expr(other, vec![])] }, rest: vec![] }),
                line: 0,
            }],
        })],
    }
}

/// A PowerShell number: whole, hexadecimal, with a fraction or exponent, a type letter, and KB to PB.
pub fn number(text: &str) -> Option<Expr> {
    let lower = text.to_lowercase();
    let (body, multiplier) = [("kb", 1i64 << 10), ("mb", 1 << 20), ("gb", 1 << 30), ("tb", 1 << 40), ("pb", 1 << 50)]
        .iter()
        .find_map(|(suffix, m)| lower.strip_suffix(suffix).map(|b| (b.to_string(), *m)))
        .unwrap_or((lower.clone(), 1));
    // (A hexadecimal number's digits include d: only an l after them is a type letter)
    let body = if body.starts_with("0x") || body.starts_with("-0x") { body } else { body.trim_end_matches(['l', 'd', 'u', 'y', 'n', 's']).to_string() };
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("-0x")) {
        // (As PowerShell reads hexadecimal: its bits, so 0xFFFFFFFF is -1, an int's, and with l a long's)
        let long = hex.ends_with('l');
        let bits = u64::from_str_radix(hex.trim_end_matches('l'), 16).ok()?;
        let n = match u32::try_from(bits) {
            Ok(small) if !long => i64::from(small as i32),
            _ => bits as i64,
        };
        let n = if body.starts_with('-') { n.checked_neg()? } else { n };
        return Some(Expr::Int(n.checked_mul(multiplier)?));
    }
    if !body.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '-' || c == '.') {
        return None;
    }
    if let Ok(n) = body.parse::<i64>() {
        return Some(Expr::Int(n.checked_mul(multiplier)?));
    }
    let f: f64 = body.parse().ok()?;
    let scaled = f * multiplier as f64;
    if multiplier > 1 && scaled.fract() == 0.0 { Some(Expr::Int(scaled as i64)) } else { Some(Expr::Float(scaled)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(source: &str) -> K {
        let Ok(mut block) = parse(source) else { panic!("{source}: {:?}", parse(source)) };
        assert_eq!(block.stmts.len(), 1, "{source}");
        block.stmts.remove(0).kind
    }

    fn command(source: &str) -> Command {
        let K::Chain(chain) = one(source) else { panic!("{source}: not a pipeline") };
        let Some(Element::Command(c)) = chain.first.elements.into_iter().next() else { panic!("{source}: not a command") };
        c
    }

    #[test]
    fn commands_have_parameters_values_and_redirections() {
        let c = command("Get-ChildItem -Path $dir -Recurse -Filter *.js -Depth:2 2>$null");
        assert!(matches!(&c.call, Call::Name(n) if n == "Get-ChildItem"));
        assert_eq!(c.args.len(), 6);
        assert!(matches!(&c.args[0], Arg::Param(n, None) if n == "Path"));
        assert!(matches!(&c.args[4], Arg::Value(Expr::Bare(_))));
        assert!(matches!(&c.args[5], Arg::Param(n, Some(Expr::Int(2))) if n == "Depth"));
        assert_eq!(c.redirects[0].op, "2>");
    }

    #[test]
    fn native_words_stay_words() {
        let c = command("esbuild --minify $_.FullName \"--outfile=$minFile\" --allow-overwrite -la 3180,8091-8114");
        assert!(matches!(&c.args[0], Arg::Value(Expr::Bare(p)) if matches!(&p[0], StrPart::Text(t) if t == "--minify")));
        assert!(matches!(&c.args[1], Arg::Value(Expr::Member(_, m)) if m == "FullName"));
        assert!(matches!(&c.args[4], Arg::Param(n, None) if n == "la"));
        assert!(matches!(&c.args[5], Arg::Value(Expr::Array(items)) if items.len() == 2));
    }

    #[test]
    fn expressions_bind_as_powershell_binds_them() {
        let K::Chain(chain) = one("$a -eq 1 -and -not $b -or $c + 2 * 3 -gt 4") else { panic!() };
        let Element::Expr(Expr::Binary(left, op, _), _) = &chain.first.elements[0] else { panic!() };
        assert_eq!(op, "or");
        assert!(matches!(left.as_ref(), Expr::Binary(_, op, _) if op == "and"));
        let K::Chain(chain) = one("'{0} {1}' -f $a, (Get-Thing)") else { panic!() };
        let Element::Expr(Expr::Binary(_, op, right), _) = &chain.first.elements[0] else { panic!() };
        assert_eq!(op, "f");
        assert!(matches!(right.as_ref(), Expr::Array(items) if items.len() == 2));
    }

    /// A type after `-is` followed by a binary operator is a type, not a cast of what follows (2026-12-10: `$n -is
    /// [int] -and $b` couldn't be read).
    #[test]
    fn a_type_before_a_binary_operator_is_not_a_cast() {
        assert!(matches!(expr("$n -is [int] -and $b"), Expr::Binary(left, op, _) if op == "and" && matches!(left.as_ref(), Expr::Binary(_, is, ty) if is == "is" && matches!(ty.as_ref(), Expr::Type(t) if t == "int"))));
        assert!(matches!(expr("[bool] -not $b"), Expr::Cast(t, _) if t == "bool"));
    }

    #[test]
    fn assignments_take_statements_and_pipelines() {
        assert!(matches!(one("$x = if ($a) { 1 } else { 2 }"), K::Assign { value, .. } if matches!(*value, Value::Stmt(_))));
        assert!(matches!(one("$global:LASTEXITCODE = 0"), K::Assign { target: Expr::Var(Var { scope: Some(s), .. }), .. } if s == "global"));
        assert!(matches!(one("$h['k'] += Get-Date"), K::Assign { target: Expr::Index(..), op, .. } if op == "+="));
        assert!(matches!(one("$i++"), K::Chain(_)));
    }

    #[test]
    fn statements_of_every_kind() {
        let source = "foreach ($s in Get-ChildItem) {\n  try { npm test } catch { Write-Host $_ } finally { Pop-Location }\n}\nfor ($i = 0; $i -lt 3; $i++) { }\ndo { $n++ } until ($n -ge 3)\nswitch ($x) { 'a' { 1 } default { 2 } }\nfunction Get-Size([long]$bytes, [switch]$Raw) { return $bytes }\nwhile ($true) { break }";
        let block = parse(source).unwrap();
        assert!(matches!(block.stmts[0].kind, K::Foreach { .. }));
        assert!(matches!(block.stmts[1].kind, K::For { .. }));
        assert!(matches!(block.stmts[2].kind, K::Do { until: true, .. }));
        assert!(matches!(&block.stmts[3].kind, K::Switch { cases, .. } if cases.len() == 2 && cases[1].0.is_none()));
        assert!(matches!(&block.stmts[4].kind, K::Function { params, .. } if params.len() == 2 && params[1].switch));
        assert_eq!(block.stmts[5].line, 8);
    }

    #[test]
    fn a_param_block_after_attributes() {
        let block = parse("[CmdletBinding()]\nparam(\n  # The port\n  [Parameter(Mandatory)][int]$Port = 8109,\n  [switch]$Network\n)\nWrite-Host $Port").unwrap();
        let K::Params(params) = &block.stmts[0].kind else { panic!("{:?}", block.stmts[0].kind) };
        assert_eq!(params.len(), 2);
        assert!(matches!(params[0].default, Some(Expr::Int(8109))));
        assert!(params[1].switch);
    }

    #[test]
    fn strings_of_every_kind() {
        let K::Chain(chain) = one("\"a $b ${c} $($d.E) `$f `n $env:HOME \"\"q\"\"\"") else { panic!() };
        let Element::Expr(Expr::Str { parts, expandable: true }, _) = &chain.first.elements[0] else { panic!() };
        assert!(matches!(&parts[1], StrPart::Var(v) if v.name == "b"));
        assert!(matches!(&parts[5], StrPart::Sub(_)));
        assert!(matches!(&parts[6], StrPart::Text(t) if t == " $f \n "));
        assert!(matches!(&parts[7], StrPart::Var(Var { name, scope: Some(s) }) if name == "HOME" && s == "env"));
        let block = parse("$t = @'\nraw $x\n'@\n$u = 'it''s'").unwrap();
        let K::Assign { value, .. } = &block.stmts[0].kind else { panic!() };
        let Value::Chain(chain) = value.as_ref() else { panic!() };
        assert!(matches!(&chain.first.elements[0], Element::Expr(Expr::Str { parts, .. }, _) if matches!(&parts[0], StrPart::Text(t) if t == "raw $x")));
    }

    #[test]
    fn numbers_with_multipliers() {
        assert!(matches!(number("1GB"), Some(Expr::Int(1_073_741_824))));
        assert!(matches!(number("1.5kb"), Some(Expr::Int(1536))));
        assert!(matches!(number("0x1F"), Some(Expr::Int(31))));
        assert!(matches!(number("10L"), Some(Expr::Int(10))));
        assert!(matches!(number("2.5"), Some(Expr::Float(f)) if f == 2.5));
        assert!(number("abc").is_none());
    }

    #[test]
    fn static_members_casts_and_methods() {
        let K::Chain(chain) = one("[System.IO.Path]::GetTempPath()") else { panic!() };
        assert!(matches!(&chain.first.elements[0], Element::Expr(Expr::StaticInvoke(t, m, a), _) if t == "System.IO.Path" && m == "GetTempPath" && a.is_empty()));
        let K::Chain(chain) = one("[int]$x.Trim().Length") else { panic!() };
        assert!(matches!(&chain.first.elements[0], Element::Expr(Expr::Cast(t, _), _) if t == "int"));
    }

    #[test]
    fn a_list_of_numbers_ternaries_and_null_coalescing() {
        let K::Foreach { items, .. } = one("foreach ($size in 16, 32) { }") else { panic!() };
        assert!(matches!(&items.first.elements[0], Element::Expr(Expr::Array(a), _) if a.len() == 2));
        let K::Chain(chain) = one("$a ? $b : $c ?? 'd'") else { panic!() };
        assert!(matches!(&chain.first.elements[0], Element::Expr(Expr::Ternary(_, _, no), _) if matches!(no.as_ref(), Expr::Binary(_, op, _) if op == "??")));
    }

    #[test]
    fn a_member_named_by_text_or_a_variable() {
        let K::Chain(chain) = one("$obj.'name'") else { panic!() };
        assert!(matches!(&chain.first.elements[0], Element::Expr(Expr::Member(_, m), _) if m == "name"));
        // (A member named by a value is read as an index, as PowerShell finds it by that name)
        let K::Chain(chain) = one("$obj.\"$key\".Length") else { panic!() };
        let Element::Expr(Expr::Member(inner, length), _) = &chain.first.elements[0] else { panic!("{chain:?}") };
        assert_eq!(length, "Length");
        assert!(matches!(inner.as_ref(), Expr::Index(_, key) if matches!(key.as_ref(), Expr::Str { parts, .. } if matches!(&parts[0], StrPart::Var(v) if v.name == "key"))));
        let K::Chain(chain) = one("$obj.$key") else { panic!() };
        assert!(matches!(&chain.first.elements[0], Element::Expr(Expr::Index(_, key), _) if matches!(key.as_ref(), Expr::Var(v) if v.name == "key")));
        let K::Chain(chain) = one("@{Key = $key; Value = $obj.\"$key\"}") else { panic!() };
        assert!(matches!(&chain.first.elements[0], Element::Expr(Expr::Hash { entries, .. }, _) if entries.len() == 2));
        assert!(parse("$obj.\"$m\"()").is_err());
    }

    #[test]
    fn a_parenthesis_after_a_bare_word_starts_the_next_argument() {
        let c = command("New-Object System.Text.UTF8Encoding($false)");
        assert_eq!(c.args.len(), 2);
        assert!(matches!(&c.args[0], Arg::Value(Expr::Bare(p)) if matches!(&p[..], [StrPart::Text(t)] if t == "System.Text.UTF8Encoding")));
        assert!(matches!(&c.args[1], Arg::Value(Expr::Paren(_))));
        let c = command("echo a{b}");
        assert!(matches!(&c.args[1], Arg::Value(Expr::ScriptBlock(_))));
    }

    #[test]
    fn script_blocks_with_a_param_block() {
        // (As a script's own param block: the block's first statement)
        for source in [
            "$f = { param($n) $n.ToString('0.00', [cultureinfo]::InvariantCulture) }",
            "$has = { param($names) @($names | Where-Object { Test-Path (Join-Path $Root $_) }).Count }",
        ] {
            let K::Assign { value, .. } = one(source) else { panic!("{source}") };
            let Value::Chain(chain) = *value else { panic!("{source}") };
            let Element::Expr(Expr::ScriptBlock(block), _) = &chain.first.elements[0] else { panic!("{source}") };
            assert_eq!(block.stmts.len(), 2, "{source}");
            assert!(matches!(&block.stmts[0].kind, K::Params(p) if p.len() == 1), "{source}");
        }
    }

    #[test]
    fn named_blocks_and_a_param_block_on_one_line() {
        let source = "function F { param([Parameter(ValueFromPipeline)]$x) begin { 'start' } process { \"got $x\" } end { 'end' } }";
        let K::Function { params, body, .. } = one(source) else { panic!("{source}") };
        assert!(params[0].pipeline);
        let names: Vec<&str> = body.stmts.iter().map(|s| if let K::Phase(n, _) = &s.kind { n.as_str() } else { "" }).collect();
        assert_eq!(names, ["begin", "process", "end"]);
    }

    /// Text nested deeper than any script needs is refused, not read until the stack overflows (which ends the
    /// whole program) or for time growing with the square of its length.
    #[test]
    fn text_nested_too_deep_is_refused() {
        let n = 20_000;
        for source in [
            format!("$x = {}1{}", "(".repeat(n), ")".repeat(n)),
            format!("$x = {}", "!".repeat(n) + "1"),
            format!("{}{}", "if (1) {".repeat(n), "}".repeat(n)),
            format!("$x = {}1{}", "@{a=".repeat(n), "}".repeat(n)),
            format!("tool {}1{}", "(tool ".repeat(n), ")".repeat(n)),
            format!("$x = \"{}a{}\"", "$(\"".repeat(n), "\")".repeat(n)),
            format!("{}1", ":a ".repeat(n)),
        ] {
            let error = crate::translate::on_own_stack(|| parse(&source)).expect_err(&source[..20]);
            assert!(error.message.contains("is nested more than"), "{}: {}", &source[..20], error.message);
        }
        // (Nesting as deep as scripts have is read)
        for (open, close) in [("(", ")"), ("$(\"", "\")"), ("if (1) {", "}")] {
            let source = format!("$x = {}1{}", open.repeat(30), close.repeat(30));
            assert!(crate::translate::powershell(&source).is_ok(), "{source}");
        }
    }

    #[test]
    fn errors_say_their_line() {
        assert_eq!(parse("Write-Host 'a'\nif ($x {").unwrap_err().line, 2);
    }

    /// The error a source is refused with: its line and what it says.
    fn error(source: &str) -> (usize, String) {
        let e = parse(source).expect_err(source);
        (e.line, e.message)
    }

    fn expr(source: &str) -> Expr {
        let K::Chain(chain) = one(source) else { panic!("{source}: not a pipeline") };
        let Some(Element::Expr(e, _)) = chain.first.elements.into_iter().next() else { panic!("{source}: not an expression") };
        e
    }

    #[test]
    fn every_error_says_what_it_needs_and_its_line() {
        for (source, line, message) in [
            ("if ($x { }", 1, "needs ')'"),
            ("foreach $x in $y { }", 1, "needs '('"),
            ("function F {", 1, "needs '}' to close what it opened"),
            ("$x = $(1", 1, "needs ')' to close what it opened"),
            ("}", 1, "has a '}' that closes nothing"),
            ("\n)", 2, "has a ')' that closes nothing"),
            ("1 2", 1, "has '2' where the statement should end"),
            ("foreach (1 in $x) { }", 1, "needs a variable after foreach ("),
            ("foreach ($i of $x) { }", 1, "needs 'in' in foreach"),
            ("for (; $i = 1; ) { }", 1, "a for loop's condition is an assignment"),
            ("do { }", 1, "needs while or until after do's block"),
            ("param(1)", 1, "needs a parameter's $name"),
            ("param($a $b)", 1, "needs ',' or ')' between parameters"),
            ("$x > a.txt = 1", 1, "can only assign to a variable, a property or an index"),
            ("$a | $b = 1", 1, "can only assign to a variable, a property or an index"),
            ("$x < 1", 1, "has '<', which PowerShell keeps for later"),
            ("sort < a.txt", 1, "has '<', which PowerShell keeps for later"),
            ("$x |", 1, "needs a command"),
            ("$x | )", 1, "has ')' where a command should be"),
            ("$x.$(1)", 1, "a member named by a value isn't translated"),
            ("$x.$m()", 1, "a method named by a value isn't translated"),
            ("$x::y", 1, "has '::' after something that isn't a type"),
            ("$x.y(1 2)", 1, "needs ',' or ')' between a method's arguments"),
            ("$x =", 1, "needs a command"),
            ("(1 +", 1, "needs a value"),
            ("$ + 1", 1, "has '$' without a name"),
            ("(1 + 1x)", 1, "can't read '1x' as a number"),
            ("(1 - -1x)", 1, "can't read '-1x' as a number"),
            ("(1 + )", 1, "has ')' where a value should be"),
            ("@{ = 1 }", 1, "needs a key in @{ }"),
            ("@{ a = 1 b = 2 }", 1, "needs ';', a new line or '}' after a value in @{ }"),
            ("@{ a 1 }", 1, "needs '='"),
            ("$a ? 1", 1, "needs ':'"),
            ("$a[1", 1, "needs ']'"),
            ("${abc", 1, "needs '}'"),
            ("\"$(1", 1, "needs ')' to close what it opened"),
            ("@'\nnever", 2, "has a here-string that isn't closed"),
            ("'open", 1, "needs a closing ' for its text"),
            ("\"open", 1, "needs a closing \" for its text"),
            ("[int\n]$x", 1, "has a type that isn't closed"),
            ("[int", 1, "needs ']'"),
        ] {
            assert_eq!(error(source), (line, message.to_string()), "{source}");
        }
    }

    #[test]
    fn statements_not_translated_are_read_whole_and_named() {
        for (source, what) in [
            ("break outer", "break to a label"),
            ("continue outer", "continue to a label"),
            (":outer foreach ($i in 1) { }", "loop labels (:name)"),
            ("try { 1 } catch { 2 } catch { 3 }", "more than one catch block"),
            ("enum Color { Red }", "'enum'"),
            ("using namespace System.IO", "'using'"),
        ] {
            assert!(matches!(one(source), K::Unsupported(w) if w == what), "{source}");
        }
        // (A class is read whole: its properties, methods and whether any is an instance's)
        let K::Class(class) = one("class Foo : Base {\n  # a note\n  static [int] $N = 1\n  hidden [string]$Name\n  [ValidateNotNull()] static [void] Go([int]$a) { $a }\n  Foo() { }\n}") else { panic!("a class") };
        assert_eq!((class.name.as_str(), class.props.len(), class.methods.len(), class.instance), ("Foo", 2, 2, true));
        assert_eq!((class.props[0].name.as_str(), class.props[0].ty.as_deref(), class.methods[0].name.as_str(), class.methods[0].ty.as_deref()), ("N", Some("int"), "Go", Some("void")));
        let K::Class(class) = one("class S { static [string] $P; static [void] M() { } }") else { panic!("a class") };
        assert!(!class.instance);
    }

    #[test]
    fn every_statement_and_its_parts() {
        assert!(matches!(one("if ($a) { 1 } else if ($b) { 2 } elseif ($c) { 3 } else { 4 }"), K::If { clauses, otherwise: Some(_) } if clauses.len() == 3));
        assert!(matches!(one("while ($a) { }"), K::While { .. }));
        assert!(matches!(one("do { } while ($a)"), K::Do { until: false, .. }));
        assert!(matches!(one("do { }\nuntil ($a)"), K::Do { until: true, .. }));
        assert!(matches!(one("foreach ($i in\n  Get-ChildItem | Select-Object -First 1\n) { }"), K::Foreach { var, .. } if var == "i"));
        assert!(matches!(one("for (;;) { }"), K::For { init: None, cond: None, step: None, .. }));
        assert!(matches!(one("for ($i = 0\n; $i -lt 1\n; $i++) { }"), K::For { init: Some(_), cond: Some(_), step: Some(_), .. }));
        let K::Switch { options, cases, .. } = one("switch -Regex -CaseSensitive ($a) {\n  ;\n  'x' { }; y { }\n  { $_ } { }\n  -1 { }\n  default { }\n}") else { panic!() };
        assert_eq!(options, ["regex", "casesensitive"]);
        assert!(matches!(&cases[1].0, Some(Expr::Bare(_))));
        assert!(matches!(&cases[2].0, Some(Expr::ScriptBlock(_))));
        assert!(matches!(&cases[3].0, Some(Expr::Int(-1))));
        assert!(cases[4].0.is_none());
        assert!(matches!(one("function { }"), K::Function { name, .. } if name.is_empty()));
        let K::Function { body, .. } = one("filter Double { $_ * 2 }") else { panic!() };
        assert!(matches!(&body.stmts[0].kind, K::Phase(name, _) if name == "process"));
        let K::Function { params, .. } = one("function F([Parameter(Mandatory, ValueFromPipeline)][ValidateNotNull()][System.Management.Automation.SwitchParameter]$On, [Parameter(Mandatory = $false, ValueFromPipeline = $false)]$Off) { }") else { panic!() };
        assert!(params[0].mandatory && params[0].pipeline && params[0].switch);
        assert!(!params[1].mandatory && !params[1].pipeline);
        assert!(matches!(one("try { } catch [System.IO.IOException], [System.Exception] { } finally { }"), K::Try { catch: Some(_), finally: Some(_), .. }));
        assert!(matches!(one("trap [System.Exception] { continue }"), K::Trap(_)));
        assert!(matches!(one("throw"), K::Throw(None)));
        assert!(matches!(one("return 1"), K::Return(Some(_))));
        assert!(matches!(one("exit"), K::Exit(None)));
        assert!(matches!(one("continue"), K::Continue));
        assert!(matches!(one("clean { }"), K::Phase(name, _) if name == "clean"));
        assert!(matches!(one("[CmdletBinding()]\n[OutputType([string])]\nparam()"), K::Params(p) if p.is_empty()));
        // (An attribute before something other than param is read as what follows: a cast here)
        assert!(matches!(one("[Diagnostics.CodeAnalysis.SuppressMessage('x', '')] $x"), K::Chain(_)));
        let block = parse("if ($a) { 1 }\n\n'next'").unwrap();
        assert!(matches!(&block.stmts[0].kind, K::If { otherwise: None, .. }) && block.stmts.len() == 2);
        let block = parse("try { }\n\n'next'").unwrap();
        assert!(matches!(&block.stmts[0].kind, K::Try { catch: None, finally: None, .. }) && block.stmts.len() == 2);
        let block = parse("# one\n'a' # two\n<# three #>").unwrap();
        let comments: Vec<&str> = block.stmts.iter().filter_map(|s| if let K::Comment(c) = &s.kind { Some(c.as_str()) } else { None }).collect();
        assert_eq!(comments, [" one", " two", " three "]);
        assert!(parse("\u{feff}'after a byte order mark'").is_ok());
    }

    #[test]
    fn every_expression_form() {
        assert!(matches!(expr("!$a"), Expr::Unary(op, _) if op == "not"));
        assert!(matches!(expr("-not $a"), Expr::Unary(op, _) if op == "not"));
        assert!(matches!(expr("-bnot 1"), Expr::Unary(op, _) if op == "bnot"));
        assert!(matches!(expr("-split $a"), Expr::Unary(op, _) if op == "split"));
        assert!(matches!(expr("-join $a"), Expr::Unary(op, _) if op == "join"));
        assert!(matches!(expr("-$a"), Expr::Unary(op, _) if op == "-"));
        assert!(matches!(expr("++$a"), Expr::Unary(op, _) if op == "++"));
        assert!(matches!(expr("$a++"), Expr::Postfix(_, op) if op == "++"));
        assert!(matches!(expr("$a.b--"), Expr::Postfix(_, op) if op == "--"));
        assert!(matches!(expr(",1"), Expr::Array(items) if items.len() == 1));
        assert!(matches!(expr("(1)"), Expr::Paren(_)));
        assert!(matches!(expr("(if ($a) { 1 })"), Expr::Paren(v) if matches!(*v, Value::Stmt(_))));
        assert!(matches!(expr("@(1; 2)"), Expr::SubArray(b) if b.stmts.len() == 2));
        assert!(matches!(expr("$(1)"), Expr::Sub(_)));
        assert!(matches!(expr("@args"), Expr::Splat(n) if n == "args"));
        assert!(matches!(expr("[ordered]@{ a = 1 }"), Expr::Hash { ordered: true, .. }));
        assert!(matches!(expr("[ordered]$h"), Expr::Cast(t, _) if t == "ordered"));
        assert!(matches!(&command("tool [int]::MaxValue [int]$x").args[..], [Arg::Value(Expr::Static(..)), Arg::Value(Expr::Cast(..))]));
        assert!(matches!(expr("@{ 'k' = 1; 2 = 2; $k = 3; (1 + 1) = 4; a.b-c = 5 }"), Expr::Hash { entries, .. } if entries.len() == 5));
        assert!(matches!(expr("[int]"), Expr::Type(t) if t == "int"));
        assert!(matches!(expr("[int[]]$a"), Expr::Cast(t, _) if t == "int[]"));
        assert!(matches!(expr("[string][int]'1'"), Expr::Cast(_, inner) if matches!(*inner, Expr::Cast(..))));
        assert!(matches!(expr("[IO.Path]::Sep"), Expr::Static(t, n) if t == "IO.Path" && n == "Sep"));
        assert!(matches!(expr("[int]::Parse('1')"), Expr::StaticInvoke(..)));
        assert!(matches!(expr("$a?.b"), Expr::Member(_, n) if n == "b"));
        assert!(matches!(expr("$a.b(\n  1,\n  2\n)"), Expr::Invoke(_, _, args) if args.len() == 2));
        assert!(matches!(expr("$a.b(1 -bor 2, -not $c)"), Expr::Invoke(_, _, args) if matches!(&args[0], Expr::Binary(_, op, _) if op == "bor")));
        assert!(matches!(expr("$a.b('{0}' -f 1)"), Expr::Invoke(_, _, args) if matches!(&args[0], Expr::Binary(_, op, _) if op == "f")));
        assert!(matches!(expr("$a.b($c * 2 - 1)"), Expr::Invoke(_, _, args) if matches!(&args[0], Expr::Binary(_, op, _) if op == "-")));
        assert!(matches!(expr("$a.'b c'"), Expr::Member(_, n) if n == "b c"));
        assert!(matches!(expr("$a[\n0\n]"), Expr::Index(..)));
        assert!(matches!(expr("1..$n"), Expr::Binary(_, op, _) if op == ".."));
        assert!(matches!(expr("$a ?? $b ?? $c"), Expr::Binary(l, op, _) if op == "??" && matches!(*l, Expr::Binary(..))));
        assert!(matches!(expr("$a ?\n  1 :\n  2"), Expr::Ternary(..)));
        assert!(matches!(expr("1 -shl 2 -bor 1"), Expr::Binary(_, op, _) if op == "bor"));
        assert!(matches!(expr("$a -and\n  $b"), Expr::Binary(_, op, _) if op == "and"));
        assert!(matches!(expr("1 +\n  2"), Expr::Binary(_, op, _) if op == "+"));
        assert!(matches!(expr("'a' -f 1"), Expr::Binary(_, op, _) if op == "f"));
        // (A word after a minus that isn't an operator: the minus of what follows)
        assert!(matches!(expr("(1 + -Foo)"), Expr::Paren(_)));
        assert!(matches!(expr("(1 + abc)"), Expr::Paren(_)));
        assert!(matches!(expr("([])"), Expr::Paren(_)));
        assert!(matches!(&one(": x"), K::Chain(_)));
        assert!(matches!(&command("tool [int]:x $a\"b\"").args[..], [Arg::Value(Expr::Type(_)), Arg::Value(_), Arg::Value(Expr::Bare(p))] if matches!(&p[0], StrPart::Var(_))));
        assert!(matches!(expr("[int]$x.Trim()"), Expr::Cast(_, inner) if matches!(*inner, Expr::Invoke(..))));
    }

    #[test]
    fn commands_and_their_words() {
        let c = command("& $tool -x");
        assert!(matches!(&c.call, Call::Amp(Expr::Var(_))));
        let c = command(". ./vars.ps1 a");
        assert!(matches!(&c.call, Call::Dot(_)) && c.args.len() == 1);
        // (A dot not followed by a space is a path: ./run)
        assert!(matches!(&command("./run").call, Call::Name(n) if n == "./run"));
        let c = command("tool -Name:value -Flag:$false -x=1 a,b \"$x\"y $(1)z (1)w @splat 1.5 {block} @{a=1} [int]$n");
        assert!(matches!(&c.args[0], Arg::Param(n, Some(Expr::Bare(_))) if n == "Name"));
        assert!(matches!(&c.args[1], Arg::Param(n, Some(Expr::Var(_))) if n == "Flag"));
        assert!(matches!(&c.args[2], Arg::Value(Expr::Bare(_))));
        assert!(matches!(&c.args[3], Arg::Value(Expr::Array(items)) if items.len() == 2));
        assert!(matches!(&c.args[4], Arg::Value(Expr::Bare(p)) if matches!(&p[0], StrPart::Var(_))));
        assert!(matches!(&c.args[5], Arg::Value(Expr::Bare(p)) if matches!(&p[0], StrPart::Sub(_))));
        assert!(matches!(&c.args[6], Arg::Value(Expr::Bare(p)) if matches!(&p[0], StrPart::Sub(_))));
        assert!(matches!(&c.args[7], Arg::Value(Expr::Splat(_))));
        assert!(matches!(&c.args[8], Arg::Value(Expr::Float(_))));
        assert!(matches!(&c.args[9], Arg::Value(Expr::ScriptBlock(_))));
        assert!(matches!(&c.args[10], Arg::Value(Expr::Hash { .. })));
        assert!(matches!(&c.args[11], Arg::Value(Expr::Cast(..))));
        let c = command("tool > out.txt 2>> err.txt 2>&1 *>$null 3>&1");
        let ops: Vec<&str> = c.redirects.iter().map(|r| r.op.as_str()).collect();
        assert_eq!(ops, [">", "2>>", "2>&1", "*>", "3>&1"]);
        assert!(c.redirects[2].target.is_none());
        let K::Chain(chain) = one("$x > out.txt 2>&1") else { panic!() };
        assert!(matches!(&chain.first.elements[0], Element::Expr(_, r) if r.len() == 2));
        let K::Chain(chain) = one("a && b || c") else { panic!() };
        assert_eq!(chain.rest.iter().map(|(and, _)| *and).collect::<Vec<_>>(), [true, false]);
        let K::Chain(chain) = one("a |\n  b |\n  c") else { panic!() };
        assert_eq!(chain.first.elements.len(), 3);
        // (An expression starts with a value: a number, a negative one, `-$x`, `++$x` and the like)
        for source in ["5", "-5", "-$x", "-(1)", "++$i", "--$i", "-not $x", ",1", "[int]'1'", "@args"] {
            assert!(matches!(&one(source), K::Chain(c) if matches!(c.first.elements[0], Element::Expr(..))), "{source}");
        }
        for source in ["-x", "- 1", "++ $i", "5x"] {
            assert!(matches!(&one(source), K::Chain(c) if matches!(c.first.elements[0], Element::Command(_))), "{source}");
        }
    }

    #[test]
    fn numbers_of_every_kind() {
        for (text, value) in [("0xff", 255), ("-0x10", -16), ("0x10kb", 16384), ("0xdl", 13), ("1tb", 1 << 40), ("1pb", 1 << 50), ("7u", 7), ("7y", 7), ("7n", 7), ("7s", 7)] {
            assert!(matches!(number(text), Some(Expr::Int(n)) if n == value), "{text}");
        }
        assert!(matches!(number("1.5"), Some(Expr::Float(f)) if f == 1.5));
        assert!(matches!(number("0.3kb"), Some(Expr::Float(f)) if (f - 307.2).abs() < 1e-9));
        assert!(matches!(number(".5"), Some(Expr::Float(f)) if f == 0.5));
        assert!(matches!(number("1e3"), Some(Expr::Float(f)) if f == 1000.0));
        // (Hexadecimal as its bits, as PowerShell reads it, and too large for a number refused, not wrapped or panicking)
        for (text, value) in [("0xFFFFFFFF", -1), ("0x80000000", -2147483648), ("0xFFFFFFFFl", 4294967295), ("0xFFFFFFFFFFFFFFFF", -1), ("0x7FFFFFFF", 2147483647)] {
            assert!(matches!(number(text), Some(Expr::Int(n)) if n == value), "{text}: {:?}", number(text));
        }
        for text in ["0xZZ", "abc", "9999999999pb", "1.2.3", "x1", "0x7FFFFFFFFFFFFFFFkb", "0x10000000000000000"] {
            assert!(number(text).is_none(), "{text}");
        }
    }
}
