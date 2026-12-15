//! Proxy Terminal's language as the parser reads it and the shell runs it.

use crate::value::Value;
use std::rc::Rc;

/// Statements run in order, with the text they were read from.
#[derive(Debug, Default)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    /// The block's text as written, between its braces
    pub source: String,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    /// Its line in the script, from 1
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    /// Pipelines joined by `&&` and `||`
    Chain(Chain),
    /// `let a.b[0] += value`, or `global name = value`
    /// `let`, `global` (the outermost scope), or `script` (the running script's own: PowerShell's `$script:`)
    Let { target: Target, op: AssignOp, value: Chain, global: bool, script: bool },
    /// `export NAME=value`, or `export NAME` to pass on a variable
    Export { name: String, value: Option<Word> },
    Unset(Vec<String>),
    If { branches: Vec<(Chain, Rc<Block>)>, otherwise: Option<Rc<Block>> },
    For { var: String, items: Chain, body: Rc<Block> },
    While { cond: Chain, body: Rc<Block> },
    Loop { body: Rc<Block> },
    /// `switch -i`: text matches its cases ignoring case
    Switch { value: Chain, ignore_case: bool, cases: Vec<(Vec<Expr>, Rc<Block>)>, default: Option<Rc<Block>> },
    Fn(Rc<FnDef>),
    /// A script's own parameters, bound from its arguments
    Params(Params),
    Try { body: Rc<Block>, catch: Option<(String, Rc<Block>)>, finally: Option<Rc<Block>> },
    Throw(Chain),
    Return(Option<Chain>),
    Exit(Option<Chain>),
    Break,
    Continue,
}

#[derive(Debug, Clone)]
pub struct Target {
    pub name: String,
    pub path: Vec<Accessor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone)]
pub struct FnDef {
    pub name: String,
    pub params: Params,
    pub body: Rc<Block>,
}

/// A function's or script's parameters: `(a, b = 1, --flag|f; a)`.
#[derive(Debug, Clone, Default)]
pub struct Params {
    pub list: Vec<Param>,
    /// Written with `; names`: those names alone are filled by place, and an argument no parameter takes is refused
    pub strict: bool,
}

impl std::ops::Deref for Params {
    type Target = Vec<Param>;

    fn deref(&self) -> &Vec<Param> {
        &self.list
    }
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    /// Other names it can be given by: `--force|f`
    pub aliases: Vec<String>,
    /// Which argument given by place it takes (the first, 0), none for one given only by name
    pub place: Option<usize>,
    /// `--name`: true when given, false (or its default) when not
    pub switch: bool,
    /// `...name`: every argument no other parameter takes, as a list
    pub rest: bool,
    pub default: Option<Expr>,
}

impl Param {
    /// The variable its value is read by: its name, each `-` as `_` (`--dry-run` is `$dry_run`), as `$dry-run` is
    /// `$dry` and the text `-run`.
    pub fn variable(&self) -> String {
        self.name.replace('-', "_")
    }
}

#[derive(Debug, Clone)]
pub struct Chain {
    pub first: Pipeline,
    pub rest: Vec<(ChainOp, Pipeline)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainOp {
    And,
    Or,
}

#[derive(Debug, Clone)]
pub struct Pipeline {
    /// `! command`: succeeds when the command fails
    pub negate: bool,
    pub stages: Vec<Stage>,
}

#[derive(Debug, Clone)]
pub enum Stage {
    Command(Command),
    /// An expression, only ever the first stage
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct Command {
    pub name: Word,
    pub args: Vec<Word>,
    pub redirects: Vec<Redirect>,
    /// `^name`: a program, even when a built-in command or function has the name
    pub program: bool,
}

#[derive(Debug, Clone)]
pub struct Redirect {
    pub what: RedirectKind,
    pub target: Option<Word>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectKind {
    /// `>`, `>>`
    Out { append: bool },
    /// `2>`, `2>>`
    Err { append: bool },
    /// `&>`, `&>>`: both
    Both { append: bool },
    /// `2>&1`
    ErrToOut,
    /// `<`
    In,
}

/// A word of a command: its parts run together into one value.
#[derive(Debug, Clone)]
pub struct Word {
    pub parts: Vec<WordPart>,
}

#[derive(Debug, Clone)]
pub enum WordPart {
    /// Text; `pattern` when written bare, so `*`, `?` and `[` in it match files and `~` at its start is home
    Text { text: String, bare: bool },
    /// `"..."`
    Quoted(Vec<StrPart>),
    Var(VarRef),
    /// `$(...)`, `(...)`, `{...}`: a value
    Expr(Expr),
}

/// A part of text in double quotes.
#[derive(Debug, Clone)]
pub enum StrPart {
    Text(String),
    Var(VarRef),
    /// `$(...)`
    Sub(Rc<Block>),
}

#[derive(Debug, Clone)]
pub struct VarRef {
    pub name: String,
    pub path: Vec<Accessor>,
}

#[derive(Debug, Clone)]
pub enum Accessor {
    Field(String),
    Index(Expr),
}

#[derive(Debug, Clone)]
pub enum Expr {
    Lit(Value),
    Str(Vec<StrPart>),
    Var(VarRef),
    /// `(...)`: what the statements output
    Sub(Rc<Block>),
    List(Vec<Expr>),
    Map(Vec<(String, Expr)>),
    Block(Rc<Block>),
    Access(Box<Expr>, Vec<Accessor>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Binary(Box<Expr>, BinOp, Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Match,
    NotMatch,
    In,
    NotIn,
    Range,
    /// `eqi`, `nei`, `lti`, `gti`, `lei`, `gei`, `ini`, `not-ini`: as their symbols, text ignoring case
    EqI,
    NeI,
    LtI,
    GtI,
    LeI,
    GeI,
    InI,
    NotInI,
}

impl BinOp {
    pub fn text(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::Match => "=~",
            BinOp::NotMatch => "!~",
            BinOp::In => "in",
            BinOp::NotIn => "not-in",
            BinOp::Range => "..",
            BinOp::EqI => "eqi",
            BinOp::NeI => "nei",
            BinOp::LtI => "lti",
            BinOp::GtI => "gti",
            BinOp::LeI => "lei",
            BinOp::GeI => "gei",
            BinOp::InI => "ini",
            BinOp::NotInI => "not-ini",
        }
    }
}
