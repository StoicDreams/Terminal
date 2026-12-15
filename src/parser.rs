//! Reads Proxy Terminal's language into statements (`ast.rs`), from the tokens `lexer.rs` reads.
//!
//! A statement is read in one of two ways by how it starts: as a command (a name, then words), or as an expression
//! (a value: text in quotes, a number, `$`, `(`, `[`). `if`, `while`, `for` and `switch` read their condition so that
//! the `{` after it starts their body rather than a block given to the command. What a piece of text is depends on
//! where it stands, so the parser asks the lexer for each token in the mode its place calls for.

use crate::ast::*;
use crate::lexer::{Lexer, Mode, Token, TokenKind};
use crate::value::Value;
use std::collections::HashMap;
use std::rc::Rc;

/// The deepest values and blocks may nest (each is read by recursion, and run by it too).
pub const MAX_DEPTH: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub column: usize,
    pub message: String,
    /// The text ended before what it started did (a brace, bracket or quote left open): more lines would finish it.
    pub incomplete: bool,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}, column {}: {}", self.line, self.column, self.message)
    }
}

/// Reads a whole script.
pub fn parse(source: &str) -> Result<Block, ParseError> {
    let mut parser = Parser::new(source);
    let stmts = parser.statements(None)?;
    Ok(Block { stmts, source: source.to_string() })
}

/// The tokens a whole script is read from (`lexer::tokenize`).
pub(crate) fn tokens(source: &str) -> Result<Vec<Token>, ParseError> {
    let mut parser = Parser::new(source);
    parser.lex.keep_tokens();
    parser.statements(None)?;
    // (The end of the text, as the last token)
    parser.lex.next(Mode::Structure)?;
    Ok(parser.lex.taken())
}

struct Parser {
    lex: Lexer,
    /// Reading a condition: a `{` ends it.
    cond: bool,
    /// Reading a statement's own commands, where `true` and `false` are the commands, not values.
    stmt: bool,
    /// How deep the values and blocks being read nest.
    depth: usize,
    /// Whether the `{` at a place starts a map, once looked at: a map's key in quotes may hold `$(...)` with more
    /// braces, which would otherwise be read again for every brace around them.
    maps: HashMap<usize, bool>,
}

type R<T> = Result<T, ParseError>;

/// The closing bracket a token is, when it is one.
fn closer(kind: &TokenKind) -> Option<char> {
    match kind {
        TokenKind::RBrace => Some('}'),
        TokenKind::RParen => Some(')'),
        _ => None,
    }
}

impl Parser {
    fn new(source: &str) -> Parser {
        Parser { lex: Lexer::new(source), cond: false, stmt: false, depth: 0, maps: HashMap::new() }
    }

    /// Reads one level deeper with `read`, or refuses text nested past [`MAX_DEPTH`].
    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        if self.depth >= MAX_DEPTH {
            return Err(self.too_deep());
        }
        self.depth += 1;
        let read = read(self);
        self.depth -= 1;
        read
    }

    fn too_deep(&self) -> ParseError {
        ParseError { incomplete: false, ..self.lex.error_at(self.lex.pos(), format!("nests deeper than {MAX_DEPTH} values or blocks")) }
    }

    /// Another operator in a run of them (`a + b + c`): each holds the ones before it, one level deeper.
    fn one_more(&self, operators: &mut usize) -> R<()> {
        *operators += 1;
        if self.depth + *operators >= MAX_DEPTH { Err(self.too_deep()) } else { Ok(()) }
    }

    fn peek(&self, mode: Mode) -> R<Token> {
        self.lex.peek(mode)
    }

    fn bump(&mut self, token: &Token) {
        self.lex.bump(token);
    }

    /// Moves past the next token when it's `kind`.
    fn eat(&mut self, mode: Mode, kind: TokenKind) -> R<bool> {
        let token = self.peek(mode)?;
        let found = token.kind == kind;
        if found {
            self.bump(&token);
        }
        Ok(found)
    }

    fn error<T>(&self, message: impl Into<String>) -> R<T> {
        Err(self.lex.error_at(self.lex.pos(), message))
    }

    /// A name a script gives a variable: not one the shell reads as its own, which would be read in its place
    /// (2026-12-15: a parameter named `env` read as the whole environment, with its tokens).
    fn own_name(&self, name: &str) -> R<()> {
        match name {
            "env" => self.error("can't name a variable 'env': $env is the environment (export NAME=value sets a variable in it)"),
            "os" | "pid" | "arch" | "scriptpath" | "scriptdir" => self.error(format!("can't name a variable '{name}': ${name} is the shell's own")),
            _ => Ok(()),
        }
    }

    /// The environment written into text needs the name of one of its variables: all of it there would put every token
    /// it holds in a log or a request.
    fn one_of_env(&self, var: &VarRef) -> R<()> {
        if var.name == "env" && var.path.is_empty() {
            return self.error("needs a variable's name after $env in text: $env.NAME, or ${env.NAME}");
        }
        Ok(())
    }

    fn expect(&mut self, kind: TokenKind, what: &str) -> R<()> {
        if self.eat(Mode::Structure, kind)? { Ok(()) } else { self.error(format!("needs {what}")) }
    }

    /// Spaces, tabs, a line continued with `\`, and a comment to the end of the line.
    fn skip_space(&mut self) -> R<()> {
        self.skip(false)
    }

    /// Spaces and line ends too.
    fn skip_space_and_lines(&mut self) -> R<()> {
        self.skip(true)
    }

    fn skip(&mut self, lines: bool) -> R<()> {
        loop {
            let token = self.peek(Mode::Structure)?;
            match token.kind {
                TokenKind::Space | TokenKind::Comment => self.bump(&token),
                TokenKind::Newline if lines => self.bump(&token),
                _ => return Ok(()),
            }
        }
    }

    fn at_end_of_statement(&self) -> R<bool> {
        let token = self.peek(Mode::Structure)?;
        Ok(matches!(token.kind, TokenKind::Eof | TokenKind::Newline | TokenKind::Semi) || closer(&token.kind).is_some())
    }

    /// Statements up to `end` (a closing brace or bracket), or the end of the text.
    fn statements(&mut self, end: Option<char>) -> R<Vec<Stmt>> {
        let mut stmts = Vec::new();
        while self.more_statements(end)? {
            let line = self.lex.line_at(self.lex.pos());
            let kind = self.statement()?;
            // (A statement ending in a block may be followed on its line)
            let block = ends_in_block(&kind);
            stmts.push(Stmt { kind, line });
            self.end_statement(end, block)?;
        }
        Ok(stmts)
    }

    /// Whether another statement comes before `end`, moving to it.
    fn more_statements(&mut self, end: Option<char>) -> R<bool> {
        loop {
            self.skip_space_and_lines()?;
            if !self.eat(Mode::Structure, TokenKind::Semi)? {
                break;
            }
        }
        let token = self.peek(Mode::Structure)?;
        match (&token.kind, closer(&token.kind), end) {
            (TokenKind::Eof, _, None) => Ok(false),
            (TokenKind::Eof, _, Some(c)) => self.error(format!("needs '{c}' to close what it opened")),
            (_, Some(c), Some(e)) if c == e => Ok(false),
            (_, Some(c), _) => self.error(format!("has a '{c}' that closes nothing")),
            _ => Ok(true),
        }
    }

    /// Checks that the statement just read ends here, unless it ended in a `block`.
    fn end_statement(&mut self, end: Option<char>, block: bool) -> R<()> {
        self.skip_space()?;
        let token = self.peek(Mode::Structure)?;
        match token.kind {
            TokenKind::Eof | TokenKind::Newline | TokenKind::Semi => Ok(()),
            _ if block || (closer(&token.kind).is_some() && closer(&token.kind) == end) => Ok(()),
            _ => {
                let c = self.lex.first_char(&token);
                self.error(format!("has '{c}' where the statement should end"))
            }
        }
    }

    /// `{ statements }`
    fn braced(&mut self) -> R<Rc<Block>> {
        self.skip_space()?;
        self.expect(TokenKind::LBrace, "'{' to start a block")?;
        self.block_to('}')
    }

    /// `( statements )`, the `(` already read.
    fn paren_block(&mut self) -> R<Rc<Block>> {
        self.block_to(')')
    }

    /// Statements up to `end`, its opening bracket already read, and the closing one.
    fn block_to(&mut self, end: char) -> R<Rc<Block>> {
        self.nested(|p| p.block_to_inner(end))
    }

    fn block_to_inner(&mut self, end: char) -> R<Rc<Block>> {
        let start = self.lex.pos();
        let was = self.cond;
        self.cond = false;
        let stmts = self.statements(Some(end))?;
        self.cond = was;
        let source = self.lex.text(start, self.lex.pos());
        // (`statements` stopped at the closing bracket)
        self.lex.next(Mode::Structure)?;
        Ok(Rc::new(Block { stmts, source: source.trim().to_string() }))
    }

    fn ident(&mut self) -> R<String> {
        let token = self.peek(Mode::Name)?;
        match token.kind.clone() {
            TokenKind::Ident(name) => {
                self.bump(&token);
                Ok(name)
            }
            _ => self.error("needs a name"),
        }
    }

    /// Moves past `word` when it's the name next.
    fn eat_word(&mut self, word: &str) -> R<bool> {
        let token = self.peek(Mode::Name)?;
        let found = matches!(&token.kind, TokenKind::Ident(name) if name == word);
        if found {
            self.bump(&token);
        }
        Ok(found)
    }

    fn statement(&mut self) -> R<StmtKind> {
        let was = self.stmt;
        let token = self.peek(Mode::Statement)?;
        let TokenKind::Keyword(keyword) = token.kind else {
            self.stmt = true;
            let chain = self.chain();
            self.stmt = was;
            return Ok(StmtKind::Chain(chain?));
        };
        self.bump(&token);
        self.stmt = false;
        let kind = self.keyword_statement(keyword);
        self.stmt = was;
        kind
    }

    /// (Each statement with more to it is read by its own function: in one, every nested block took the stack of them
    /// all, and 80 deep overflowed a thread's usual 2 MB, 2026-12-15)
    fn keyword_statement(&mut self, keyword: &'static str) -> R<StmtKind> {
        self.skip_space()?;
        match keyword {
            "if" => self.if_statement(),
            "for" => self.for_statement(),
            "while" => self.while_statement(),
            "loop" => self.braced().map(|body| StmtKind::Loop { body }),
            "switch" => self.switch_statement(),
            "fn" => self.fn_statement(),
            "let" | "global" | "script" => self.let_statement(keyword),
            "export" => self.export_statement(),
            "unset" => self.unset_statement(),
            "try" => self.try_statement(),
            _ => self.short_statement(keyword),
        }
    }

    fn short_statement(&mut self, keyword: &'static str) -> R<StmtKind> {
        Ok(match keyword {
            "else" => return self.error("has 'else' without an 'if' before it"),
            "params" => {
                self.expect(TokenKind::LParen, "'(' to start the parameters")?;
                StmtKind::Params(self.params()?)
            }
            "throw" => StmtKind::Throw(self.chain()?),
            "return" => StmtKind::Return(self.optional_chain()?),
            "exit" => StmtKind::Exit(self.optional_chain()?),
            "break" => StmtKind::Break,
            "continue" => StmtKind::Continue,
            _ => unreachable!("every keyword is read"),
        })
    }

    fn while_statement(&mut self) -> R<StmtKind> {
        Ok(StmtKind::While { cond: self.condition()?, body: self.braced()? })
    }

    fn if_statement(&mut self) -> R<StmtKind> {
        let mut branches = vec![(self.condition()?, self.braced()?)];
        let mut otherwise = None;
        loop {
            let save = self.lex.pos();
            self.skip_space_and_lines()?;
            if !self.eat_word("else")? {
                self.lex.reset(save);
                break;
            }
            self.skip_space()?;
            if self.eat_word("if")? {
                self.skip_space()?;
                branches.push((self.condition()?, self.braced()?));
            } else {
                otherwise = Some(self.braced()?);
                break;
            }
        }
        Ok(StmtKind::If { branches, otherwise })
    }

    fn for_statement(&mut self) -> R<StmtKind> {
        let var = self.ident()?;
        self.own_name(&var)?;
        self.skip_space()?;
        if !self.eat(Mode::Infix, TokenKind::Op(BinOp::In))? {
            // (At `in` with no space after it, say so after it: at the end of the text more may follow)
            self.eat_word("in")?;
            return self.error("needs 'in' after the for loop's name");
        }
        self.skip_space()?;
        Ok(StmtKind::For { var, items: self.condition()?, body: self.braced()? })
    }

    fn switch_statement(&mut self) -> R<StmtKind> {
        let ignore_case = self.eat(Mode::Flag, TokenKind::Flag("-i".into()))?;
        if ignore_case {
            self.skip_space()?;
        }
        let value = self.condition()?;
        self.skip_space()?;
        self.expect(TokenKind::LBrace, "'{' to start the cases")?;
        let mut cases = Vec::new();
        let mut default = None;
        loop {
            self.skip_space_and_lines()?;
            let token = self.peek(Mode::SwitchCase)?;
            match token.kind {
                TokenKind::RBrace => {
                    self.bump(&token);
                    break;
                }
                TokenKind::Case => {
                    self.bump(&token);
                    let mut values = Vec::new();
                    loop {
                        self.skip_space()?;
                        let was = self.cond;
                        self.cond = true;
                        values.push(self.expr()?);
                        self.cond = was;
                        self.skip_space()?;
                        if !self.eat(Mode::Structure, TokenKind::Comma)? {
                            break;
                        }
                    }
                    cases.push((values, self.braced()?));
                }
                TokenKind::Default => {
                    self.bump(&token);
                    default = Some(self.braced()?);
                }
                _ => return self.error("needs 'case', 'default' or '}' in a switch"),
            }
        }
        Ok(StmtKind::Switch { value, ignore_case, cases, default })
    }

    fn fn_statement(&mut self) -> R<StmtKind> {
        let token = self.peek(Mode::DashedName)?;
        let TokenKind::Name(name) = token.kind.clone() else {
            return self.error("needs the function's name");
        };
        self.bump(&token);
        self.skip_space()?;
        let params = if self.eat(Mode::Structure, TokenKind::LParen)? { self.params()? } else { Params::default() };
        Ok(StmtKind::Fn(Rc::new(FnDef { name, params, body: self.braced()? })))
    }

    fn let_statement(&mut self, keyword: &'static str) -> R<StmtKind> {
        let name = self.ident()?;
        self.own_name(&name)?;
        let path = if keyword == "let" { self.accessors()? } else { Vec::new() };
        self.skip_space()?;
        let token = self.peek(Mode::Assign)?;
        let TokenKind::Assign(op) = token.kind else {
            return self.error(format!("needs '=' after {keyword} {name}"));
        };
        self.bump(&token);
        self.skip_space()?;
        Ok(StmtKind::Let { target: Target { name, path }, op, value: self.chain()?, global: keyword == "global", script: keyword == "script" })
    }

    fn export_statement(&mut self) -> R<StmtKind> {
        let token = self.peek(Mode::EnvName)?;
        let TokenKind::EnvName(name) = token.kind.clone() else {
            return self.error("needs the environment variable's name");
        };
        self.bump(&token);
        self.skip_space()?;
        let value = if self.eat(Mode::Structure, TokenKind::Equals)? {
            self.skip_space()?;
            Some(self.word()?.unwrap_or(Word { parts: vec![] }))
        } else {
            None
        };
        Ok(StmtKind::Export { name, value })
    }

    fn unset_statement(&mut self) -> R<StmtKind> {
        let mut names = Vec::new();
        while !self.at_end_of_statement()? {
            names.push(self.ident()?);
            self.skip_space()?;
        }
        Ok(StmtKind::Unset(names))
    }

    fn try_statement(&mut self) -> R<StmtKind> {
        let body = self.braced()?;
        let mut catch = None;
        let mut finally = None;
        let save = self.lex.pos();
        self.skip_space_and_lines()?;
        if self.eat_word("catch")? {
            self.skip_space()?;
            let token = self.peek(Mode::Name)?;
            let name = match token.kind.clone() {
                TokenKind::Ident(name) => {
                    self.bump(&token);
                    self.own_name(&name)?;
                    name
                }
                _ => "error".into(),
            };
            catch = Some((name, self.braced()?));
        } else {
            self.lex.reset(save);
        }
        let save = self.lex.pos();
        self.skip_space_and_lines()?;
        if self.eat_word("finally")? {
            finally = Some(self.braced()?);
        } else {
            self.lex.reset(save);
        }
        if catch.is_none() && finally.is_none() {
            return self.error("needs 'catch' or 'finally' after try's block");
        }
        Ok(StmtKind::Try { body, catch, finally })
    }

    fn optional_chain(&mut self) -> R<Option<Chain>> {
        self.skip_space()?;
        if self.at_end_of_statement()? { Ok(None) } else { self.chain().map(Some) }
    }

    /// `name, name|alias = default, --switch; filled, by, place)`, the `(` already read.
    fn params(&mut self) -> R<Params> {
        let mut params: Vec<Param> = Vec::new();
        loop {
            self.skip_space_and_lines()?;
            if self.eat(Mode::Structure, TokenKind::RParen)? {
                for (place, param) in params.iter_mut().filter(|p| !p.switch && !p.rest).enumerate() {
                    param.place = Some(place);
                }
                return Ok(Params { list: params, strict: false });
            }
            if self.eat(Mode::Structure, TokenKind::Semi)? {
                return self.places(params);
            }
            let switch = self.eat(Mode::Param, TokenKind::DashDash)?;
            let rest = !switch && self.eat(Mode::Param, TokenKind::Dots)?;
            let token = self.peek(Mode::DashedName)?;
            let TokenKind::Name(name) = token.kind.clone() else {
                return self.error("needs a parameter's name");
            };
            self.bump(&token);
            self.own_name(&name)?;
            let mut aliases = Vec::new();
            while self.eat(Mode::Structure, TokenKind::Pipe)? {
                let token = self.peek(Mode::DashedName)?;
                let TokenKind::Name(alias) = token.kind.clone() else {
                    return self.error("needs the parameter's other name after '|'");
                };
                self.bump(&token);
                aliases.push(alias);
            }
            self.skip_space()?;
            let default = if self.eat(Mode::Structure, TokenKind::Equals)? {
                self.skip_space()?;
                Some(self.expr()?)
            } else {
                None
            };
            params.push(Param { name, aliases, place: None, switch, rest, default });
            self.skip_space_and_lines()?;
            let token = self.peek(Mode::Structure)?;
            match token.kind {
                TokenKind::Comma => self.bump(&token),
                TokenKind::RParen | TokenKind::Semi => {}
                _ => return self.error("needs ',' or ')' after a parameter"),
            }
        }
    }

    /// `; names)` after the parameters, the `;` already read: the ones filled by place, in that order.
    fn places(&mut self, mut params: Vec<Param>) -> R<Params> {
        let mut place = 0;
        loop {
            self.skip_space_and_lines()?;
            if self.eat(Mode::Structure, TokenKind::RParen)? {
                return Ok(Params { list: params, strict: true });
            }
            let token = self.peek(Mode::DashedName)?;
            let TokenKind::Name(name) = token.kind.clone() else {
                return self.error("needs the name of a parameter filled by place");
            };
            let Some(param) = params.iter_mut().find(|p| p.name == name && !p.switch && !p.rest && p.place.is_none()) else {
                return self.error(format!("has no parameter '{name}' to fill by place"));
            };
            param.place = Some(place);
            place += 1;
            self.bump(&token);
            self.skip_space_and_lines()?;
            let token = self.peek(Mode::Structure)?;
            match token.kind {
                TokenKind::Comma => self.bump(&token),
                TokenKind::RParen => {}
                _ => return self.error("needs ',' or ')' after a parameter filled by place"),
            }
        }
    }

    /// A condition: a chain whose commands end at `{`.
    fn condition(&mut self) -> R<Chain> {
        let was = self.cond;
        self.cond = true;
        let chain = self.chain();
        self.cond = was;
        chain
    }

    fn chain(&mut self) -> R<Chain> {
        let first = self.pipeline()?;
        let mut rest = Vec::new();
        loop {
            self.skip_space()?;
            let token = self.peek(Mode::Structure)?;
            let op = match token.kind {
                TokenKind::AndAnd => ChainOp::And,
                TokenKind::OrOr => ChainOp::Or,
                _ => return Ok(Chain { first, rest }),
            };
            self.bump(&token);
            self.skip_space_and_lines()?;
            rest.push((op, self.pipeline()?));
        }
    }

    fn pipeline(&mut self) -> R<Pipeline> {
        self.skip_space()?;
        let negate = self.eat(Mode::Stage { stmt: self.stmt }, TokenKind::Negate)?;
        if negate {
            self.skip_space()?;
        }
        let mut stages = vec![self.stage(true)?];
        loop {
            self.skip_space()?;
            if self.eat(Mode::Structure, TokenKind::Pipe)? {
                self.skip_space_and_lines()?;
                stages.push(self.stage(false)?);
            } else {
                return Ok(Pipeline { negate, stages });
            }
        }
    }

    fn stage(&mut self, first: bool) -> R<Stage> {
        self.skip_space()?;
        let token = match self.peek(Mode::Stage { stmt: self.stmt }) {
            Ok(token) => token,
            // (A value that can't be read, after `|`: say first that a value can't go there)
            Err(_) if !first && self.peek(Mode::Operand).is_err() => {
                return self.error("needs a command after '|'; to pass a value along, start with it");
            }
            Err(error) => return Err(error),
        };
        let value = match token.kind {
            TokenKind::Var(_)
            | TokenKind::SpecialVar(_)
            | TokenKind::DollarParen
            | TokenKind::DollarBrace
            | TokenKind::StrStart
            | TokenKind::Quoted(_)
            | TokenKind::LParen
            | TokenKind::LBracket
            | TokenKind::Bang
            | TokenKind::Minus
            | TokenKind::Op(_)
            | TokenKind::Number(_)
            | TokenKind::Bare(_) => true,
            TokenKind::LBrace => !self.cond,
            _ => false,
        };
        if !value {
            return self.command(token).map(Stage::Command);
        }
        if !first {
            return self.error("needs a command after '|'; to pass a value along, start with it");
        }
        self.whole_value().map(Stage::Expr)
    }

    /// A value that's all of its stage.
    fn whole_value(&mut self) -> R<Expr> {
        let expr = self.expr()?;
        self.skip_space()?;
        let token = self.peek(Mode::Structure)?;
        let ends = match token.kind {
            TokenKind::Eof
            | TokenKind::Newline
            | TokenKind::Semi
            | TokenKind::Pipe
            | TokenKind::OrOr
            | TokenKind::AndAnd
            | TokenKind::Amp
            | TokenKind::RParen
            | TokenKind::RBrace => true,
            TokenKind::LBrace => self.cond,
            _ => false,
        };
        if !ends {
            return self
                .error("has more after a value; to run a program named by text or a variable, use: run <name> <args>");
        }
        Ok(expr)
    }

    /// A command, `first` its first token as a stage reads it.
    fn command(&mut self, first: Token) -> R<Command> {
        let program = first.kind == TokenKind::Caret;
        if program {
            self.bump(&first);
        }
        let Some(name) = self.word()? else {
            return self.error("needs a command");
        };
        let mut args = Vec::new();
        let mut redirects = Vec::new();
        loop {
            self.skip_space()?;
            let token = self.peek(Mode::Arg)?;
            if let TokenKind::Redirect(what) = token.kind {
                self.bump(&token);
                redirects.push(self.redirect(what)?);
                continue;
            }
            match self.word()? {
                Some(word) => args.push(word),
                None => break,
            }
        }
        Ok(Command { name, args, redirects, program })
    }

    /// A redirection's file, its symbol already read.
    fn redirect(&mut self, what: RedirectKind) -> R<Redirect> {
        if what == RedirectKind::ErrToOut {
            return Ok(Redirect { what, target: None });
        }
        self.skip_space()?;
        match self.word()? {
            Some(target) => Ok(Redirect { what, target: Some(target) }),
            None => self.error("needs a file after the redirection"),
        }
    }

    /// One word of a command, or none at the end of the command.
    fn word(&mut self) -> R<Option<Word>> {
        let mut parts: Vec<WordPart> = Vec::new();
        loop {
            let mode = if parts.is_empty() { Mode::WordStart } else { Mode::WordRest };
            let token = self.peek(mode)?;
            match token.kind.clone() {
                TokenKind::Text(text) => {
                    self.bump(&token);
                    match parts.last_mut() {
                        Some(WordPart::Text { text: last, bare: true }) => last.push_str(&text),
                        _ => parts.push(WordPart::Text { text, bare: true }),
                    }
                }
                TokenKind::Quoted(text) => {
                    self.bump(&token);
                    parts.push(WordPart::Text { text, bare: false });
                }
                TokenKind::LBrace if self.cond => break,
                TokenKind::StrStart
                | TokenKind::Var(_)
                | TokenKind::SpecialVar(_)
                | TokenKind::DollarParen
                | TokenKind::DollarBrace
                | TokenKind::LParen
                | TokenKind::LBrace => parts.push(self.word_part(token)?),
                _ => break,
            }
        }
        if parts.len() > 1 {
            for part in &parts {
                if let WordPart::Var(var) = part {
                    self.one_of_env(var)?;
                }
            }
        }
        Ok(if parts.is_empty() { None } else { Some(Word { parts }) })
    }

    /// A part of a word that may hold others: text in double quotes, a variable, `(...)` or `{...}`.
    fn word_part(&mut self, token: Token) -> R<WordPart> {
        match token.kind {
            TokenKind::StrStart => {
                self.bump(&token);
                self.string().map(WordPart::Quoted)
            }
            TokenKind::LParen => {
                self.bump(&token);
                let block = self.paren_block()?;
                let accessors = self.accessors()?;
                Ok(WordPart::Expr(with_accessors(Expr::Sub(block), accessors)))
            }
            TokenKind::LBrace => self.brace_value(token).map(WordPart::Expr),
            _ => self.dollar(token, true),
        }
    }

    /// `{...}` as a value, at its `{`: a map when it starts with `key:` or is empty, else a block.
    fn brace_value(&mut self, open: Token) -> R<Expr> {
        self.bump(&open);
        self.skip_space_and_lines()?;
        if self.eat(Mode::Structure, TokenKind::RBrace)? {
            return Ok(Expr::Map(Vec::new()));
        }
        if self.is_map() {
            return self.map_entries();
        }
        self.lex.reset(open.start);
        self.braced().map(Expr::Block)
    }

    /// Whether what comes next, after a `{`, is a map's first key, looked at once for each place.
    fn is_map(&mut self) -> bool {
        let mark = self.lex.pos();
        if let Some(known) = self.maps.get(&mark) {
            return *known;
        }
        let (cond, stmt, depth) = (self.cond, self.stmt, self.depth);
        let is_map = self.starts_map();
        (self.cond, self.stmt, self.depth) = (cond, stmt, depth);
        self.lex.reset(mark);
        self.maps.insert(mark, is_map);
        is_map
    }

    /// A map's keys and values, and the `}` after them.
    fn map_entries(&mut self) -> R<Expr> {
        let mut entries = Vec::new();
        loop {
            self.skip_space_and_lines()?;
            if self.eat(Mode::Structure, TokenKind::RBrace)? {
                return Ok(Expr::Map(entries));
            }
            let key = self.map_key()?;
            self.skip_space()?;
            if self.peek(Mode::Structure)?.kind == TokenKind::DoubleColon {
                return self.error("has '::' after a map's key, which takes one ':'");
            }
            self.expect(TokenKind::Colon, "':' after a map's key")?;
            self.skip_space_and_lines()?;
            let was = self.cond;
            self.cond = false;
            let value = self.expr()?;
            self.cond = was;
            entries.push((key, value));
            self.skip_space_and_lines()?;
            let token = self.peek(Mode::Structure)?;
            match token.kind {
                TokenKind::Comma => self.bump(&token),
                TokenKind::RBrace => {}
                _ => return self.error("needs ',' or '}' in a map"),
            }
        }
    }

    /// Whether a map's first key and its `:` come next (the caller goes back to read them).
    fn starts_map(&mut self) -> bool {
        let Ok(token) = self.peek(Mode::MapKey) else { return false };
        let key = match token.kind {
            TokenKind::StrStart => {
                self.bump(&token);
                self.string().is_ok()
            }
            TokenKind::Quoted(_) => {
                self.bump(&token);
                true
            }
            // (A bare key starts as a name does)
            TokenKind::Name(_) if matches!(self.peek(Mode::Name), Ok(Token { kind: TokenKind::Ident(_), .. })) => {
                self.bump(&token);
                true
            }
            _ => false,
        };
        key && self.skip_space().is_ok()
            && matches!(self.peek(Mode::Structure), Ok(Token { kind: TokenKind::Colon, .. }))
    }

    fn map_key(&mut self) -> R<String> {
        let token = self.peek(Mode::MapKey)?;
        match token.kind.clone() {
            TokenKind::StrStart => {
                self.bump(&token);
                Ok(self
                    .string()?
                    .into_iter()
                    .map(|p| match p {
                        StrPart::Text(t) => t,
                        _ => String::new(),
                    })
                    .collect())
            }
            TokenKind::Quoted(key) | TokenKind::Name(key) => {
                self.bump(&token);
                Ok(key)
            }
            _ => self.error("needs a map's key"),
        }
    }

    /// Text in double quotes, the `"` already read.
    fn string(&mut self) -> R<Vec<StrPart>> {
        let mut parts = Vec::new();
        let mut text = String::new();
        loop {
            let token = self.peek(Mode::Str)?;
            match token.kind.clone() {
                TokenKind::StrEnd => {
                    self.bump(&token);
                    break;
                }
                TokenKind::StrText(more) => {
                    self.bump(&token);
                    text.push_str(&more);
                }
                _ => {
                    if !text.is_empty() {
                        parts.push(StrPart::Text(std::mem::take(&mut text)));
                    }
                    parts.push(match self.dollar(token, false)? {
                        WordPart::Var(var) => {
                            self.one_of_env(&var)?;
                            StrPart::Var(var)
                        }
                        WordPart::Expr(Expr::Sub(block)) => StrPart::Sub(block),
                        _ => unreachable!("dollar gives a variable or a sub-expression"),
                    });
                }
            }
        }
        if !text.is_empty() || parts.is_empty() {
            parts.push(StrPart::Text(text));
        }
        Ok(parts)
    }

    /// `$name`, `${name.field}`, `$(...)`, `$?`, `$1`, at its token. In a command's words a variable takes `.field`
    /// and `[i]` after it; in quoted text only `${...}` does, and `$env` its `.NAME`.
    fn dollar(&mut self, token: Token, accessors: bool) -> R<WordPart> {
        self.bump(&token);
        match token.kind {
            TokenKind::DollarParen => self.paren_block().map(|block| WordPart::Expr(Expr::Sub(block))),
            _ => self.variable(token.kind, accessors),
        }
    }

    fn variable(&mut self, kind: TokenKind, accessors: bool) -> R<WordPart> {
        match kind {
            TokenKind::DollarBrace => {
                let name = self.ident()?;
                let path = self.accessors()?;
                self.expect(TokenKind::RBrace, "'}' to close ${")?;
                Ok(WordPart::Var(VarRef { name, path }))
            }
            TokenKind::SpecialVar(name) => Ok(WordPart::Var(VarRef { name, path: vec![] })),
            TokenKind::Var(name) => {
                let mut path = if accessors { self.accessors()? } else { Vec::new() };
                if !accessors && name == "env" {
                    let token = self.peek(Mode::Accessor)?;
                    if let TokenKind::Field(field) = token.kind.clone() {
                        self.bump(&token);
                        path.push(Accessor::Field(field));
                    }
                }
                Ok(WordPart::Var(VarRef { name, path }))
            }
            _ => unreachable!("dollar is given a variable's token"),
        }
    }

    /// `.field` and `[index]` straight after a value.
    fn accessors(&mut self) -> R<Vec<Accessor>> {
        let mut path = Vec::new();
        loop {
            let token = self.peek(Mode::Accessor)?;
            match token.kind.clone() {
                TokenKind::Field(name) => {
                    self.bump(&token);
                    path.push(Accessor::Field(name));
                }
                TokenKind::LBracket => {
                    self.bump(&token);
                    self.skip_space()?;
                    let was = self.cond;
                    self.cond = false;
                    let index = self.expr()?;
                    self.cond = was;
                    self.skip_space()?;
                    self.expect(TokenKind::RBracket, "']' to close the index")?;
                    path.push(Accessor::Index(index));
                }
                _ => return Ok(path),
            }
        }
    }

    // Expressions, from the loosest binding to the tightest.

    /// The operator next when it's one of `ops`.
    fn infix(&mut self, ops: fn(BinOp) -> bool) -> R<Option<BinOp>> {
        let token = self.peek(Mode::Infix)?;
        match token.kind {
            TokenKind::Op(op) if ops(op) => {
                self.bump(&token);
                Ok(Some(op))
            }
            _ => Ok(None),
        }
    }

    fn expr(&mut self) -> R<Expr> {
        let left = self.range()?;
        self.skip_space()?;
        let comparison = |op| {
            !matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem | BinOp::Range)
        };
        let Some(op) = self.infix(comparison)? else { return Ok(left) };
        self.skip_space_and_lines()?;
        let right = self.range()?;
        Ok(Expr::Binary(Box::new(left), op, Box::new(right)))
    }

    fn range(&mut self) -> R<Expr> {
        let left = self.additive()?;
        if self.infix(|op| op == BinOp::Range)?.is_some() {
            let right = self.additive()?;
            return Ok(Expr::Binary(Box::new(left), BinOp::Range, Box::new(right)));
        }
        Ok(left)
    }

    fn additive(&mut self) -> R<Expr> {
        let mut left = self.multiplicative()?;
        let mut operators = 0;
        loop {
            self.skip_space()?;
            let Some(op) = self.infix(|op| matches!(op, BinOp::Add | BinOp::Sub))? else { return Ok(left) };
            self.one_more(&mut operators)?;
            self.skip_space_and_lines()?;
            let right = self.multiplicative()?;
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
    }

    fn multiplicative(&mut self) -> R<Expr> {
        let mut left = self.unary()?;
        let mut operators = 0;
        loop {
            self.skip_space()?;
            let Some(op) = self.infix(|op| matches!(op, BinOp::Mul | BinOp::Div | BinOp::Rem))? else {
                return Ok(left);
            };
            self.one_more(&mut operators)?;
            self.skip_space_and_lines()?;
            let right = self.unary()?;
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
    }

    fn unary(&mut self) -> R<Expr> {
        self.nested(Self::unary_inner)
    }

    fn unary_inner(&mut self) -> R<Expr> {
        self.skip_space()?;
        let token = self.peek(Mode::Operand)?;
        match token.kind {
            TokenKind::Bang => {
                self.bump(&token);
                Ok(Expr::Not(Box::new(self.unary()?)))
            }
            TokenKind::Minus => {
                self.bump(&token);
                Ok(Expr::Neg(Box::new(self.unary()?)))
            }
            _ => {
                let primary = self.primary(token)?;
                let path = self.accessors()?;
                Ok(with_accessors(primary, path))
            }
        }
    }

    /// A value, at its first token.
    fn primary(&mut self, token: Token) -> R<Expr> {
        match token.kind.clone() {
            TokenKind::Eof => self.error("needs a value"),
            TokenKind::Var(_) | TokenKind::SpecialVar(_) | TokenKind::DollarParen | TokenKind::DollarBrace => {
                self.dollar_value(token)
            }
            TokenKind::StrStart => {
                self.bump(&token);
                self.string().map(Expr::Str)
            }
            TokenKind::Quoted(text) => {
                self.bump(&token);
                Ok(Expr::Lit(Value::Str(text)))
            }
            TokenKind::LParen => {
                self.bump(&token);
                self.paren_block().map(Expr::Sub)
            }
            TokenKind::LBracket => {
                self.bump(&token);
                self.list_items()
            }
            TokenKind::LBrace if self.cond => self.error("needs a value before '{'"),
            TokenKind::LBrace => self.brace_value(token),
            TokenKind::Number(n) => {
                self.bump(&token);
                Ok(Expr::Lit(n.value()))
            }
            TokenKind::Bare(word) => {
                self.bump(&token);
                Ok(Expr::Lit(match word.as_str() {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    "null" => Value::Null,
                    _ => Value::Str(word),
                }))
            }
            _ => {
                let c = self.lex.first_char(&token);
                self.error(format!("has '{c}' where a value should be"))
            }
        }
    }

    fn dollar_value(&mut self, token: Token) -> R<Expr> {
        match self.dollar(token, true)? {
            WordPart::Var(var) => Ok(Expr::Var(var)),
            WordPart::Expr(expr) => Ok(expr),
            _ => unreachable!("dollar gives a variable or a sub-expression"),
        }
    }

    /// A list's items and the `]` after them, its `[` already read.
    fn list_items(&mut self) -> R<Expr> {
        let mut items = Vec::new();
        let was = self.cond;
        self.cond = false;
        loop {
            self.skip_space_and_lines()?;
            if self.eat(Mode::Structure, TokenKind::RBracket)? {
                break;
            }
            items.push(self.expr()?);
            self.skip_space_and_lines()?;
            let token = self.peek(Mode::Structure)?;
            match token.kind {
                TokenKind::Comma => self.bump(&token),
                TokenKind::RBracket => {}
                _ => return self.error("needs ',' or ']' in a list"),
            }
        }
        self.cond = was;
        Ok(Expr::List(items))
    }
}

fn with_accessors(expr: Expr, path: Vec<Accessor>) -> Expr {
    if path.is_empty() {
        return expr;
    }
    match expr {
        Expr::Var(mut var) => {
            var.path.extend(path);
            Expr::Var(var)
        }
        other => Expr::Access(Box::new(other), path),
    }
}

fn ends_in_block(kind: &StmtKind) -> bool {
    matches!(
        kind,
        StmtKind::If { .. }
            | StmtKind::For { .. }
            | StmtKind::While { .. }
            | StmtKind::Loop { .. }
            | StmtKind::Switch { .. }
            | StmtKind::Fn(_)
            | StmtKind::Try { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(source: &str) -> StmtKind {
        let mut block = parse(source).unwrap_or_else(|e| panic!("{source}: {e}"));
        assert_eq!(block.stmts.len(), 1, "{source}");
        block.stmts.remove(0).kind
    }

    fn command(source: &str) -> Command {
        match one(source) {
            StmtKind::Chain(Chain { mut first, rest }) if rest.is_empty() => match first.stages.remove(0) {
                Stage::Command(c) => c,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    fn text_of(word: &Word) -> String {
        word.parts
            .iter()
            .map(|p| match p {
                WordPart::Text { text, .. } => text.clone(),
                WordPart::Var(v) => format!("${}", v.name),
                WordPart::Quoted(_) => "\"..\"".into(),
                WordPart::Expr(_) => "(..)".into(),
            })
            .collect()
    }

    #[test]
    fn a_command_has_its_words_and_redirections() {
        let c = command("cargo build --release > out.txt 2>&1 2> /dev/null");
        assert_eq!(text_of(&c.name), "cargo");
        assert_eq!(c.args.iter().map(text_of).collect::<Vec<_>>(), ["build", "--release"]);
        assert_eq!(c.redirects.len(), 3);
        assert_eq!(c.redirects[0].what, RedirectKind::Out { append: false });
        assert_eq!(c.redirects[1].what, RedirectKind::ErrToOut);
        assert_eq!(c.redirects[2].what, RedirectKind::Err { append: false });
    }

    #[test]
    fn words_join_their_parts() {
        let c = command(r#"esbuild "--outfile=$min" --x=$y.name 'a b'c ~/x"#);
        assert_eq!(c.args.len(), 4);
        assert!(matches!(&c.args[1].parts[1], WordPart::Var(v) if v.name == "y" && v.path.len() == 1));
        assert_eq!(text_of(&c.args[2]), "a bc");
    }

    #[test]
    fn statements_split_on_lines_and_semicolons_and_comments_are_skipped() {
        let block = parse("echo a; echo b # note\n\n# whole line\necho c").unwrap();
        assert_eq!(block.stmts.len(), 3);
        assert_eq!(block.stmts[2].line, 4);
    }

    #[test]
    fn pipes_and_chains_carry_on_to_the_next_line() {
        let StmtKind::Chain(chain) = one("ls |\n  where { $it.size > 1 } &&\n echo ok || echo no") else { panic!() };
        assert_eq!(chain.first.stages.len(), 2);
        assert_eq!(chain.rest.len(), 2);
        assert_eq!(chain.rest[1].0, ChainOp::Or);
    }

    #[test]
    fn a_statement_starting_with_a_value_is_an_expression() {
        for source in ["$x + 1", "\"text\"", "'raw'", "(ls)", "[1, 2]", "42", "-3", "null", "$list | count", "!$x"] {
            let StmtKind::Chain(chain) = one(source) else { panic!("{source}") };
            assert!(matches!(chain.first.stages[0], Stage::Expr(_)), "{source}");
        }
        for source in ["7z x a.7z", "ls", "truecrypt", "./run.sh", "true", "false && echo"] {
            let StmtKind::Chain(chain) = one(source) else { panic!("{source}") };
            assert!(matches!(chain.first.stages[0], Stage::Command(_)), "{source}");
        }
    }

    #[test]
    fn expressions_bind_as_usual() {
        let StmtKind::Chain(chain) = one("1 + 2 * 3 == 7") else { panic!() };
        let Stage::Expr(Expr::Binary(left, BinOp::Eq, _)) = &chain.first.stages[0] else { panic!() };
        let Expr::Binary(_, BinOp::Add, right) = left.as_ref() else { panic!() };
        assert!(matches!(right.as_ref(), Expr::Binary(_, BinOp::Mul, _)));
    }

    #[test]
    fn if_conditions_end_at_their_block_and_else_may_start_the_next_line() {
        let StmtKind::If { branches, otherwise } =
            one("if exists Cargo.toml {\n cargo test\n}\nelse if $n > 2 { a } else { b }")
        else {
            panic!()
        };
        assert_eq!(branches.len(), 2);
        assert!(otherwise.is_some());
        let Stage::Command(c) = &branches[0].0.first.stages[0] else { panic!() };
        assert_eq!(c.args.len(), 1);
    }

    #[test]
    fn loops_functions_and_try() {
        assert!(matches!(one("for f in (ls) { echo $f }"), StmtKind::For { .. }));
        assert!(matches!(one("while $n < 3 { let n += 1 }"), StmtKind::While { .. }));
        let StmtKind::Fn(def) = one("fn greet(who, greeting = \"Hi\", --loud) { echo $greeting $who }") else { panic!() };
        assert_eq!(def.params.len(), 3);
        assert!(def.params[2].switch);
        let StmtKind::Try { catch, finally, .. } = one("try { a } catch err { b }\nfinally { c }") else { panic!() };
        assert_eq!(catch.unwrap().0, "err");
        assert!(finally.is_some());
        let StmtKind::Switch { cases, default, ignore_case, .. } = one("switch $x { case \"a\", \"b\" { 1 } default { 2 } }") else {
            panic!()
        };
        assert!(!ignore_case);
        assert!(matches!(one("switch -i $x { }"), StmtKind::Switch { ignore_case: true, .. }));
        assert_eq!(cases[0].0.len(), 2);
        assert!(default.is_some());
    }

    #[test]
    fn let_takes_a_path_and_an_operator() {
        let StmtKind::Let { target, op, .. } = one("let map.key[0] += 2") else { panic!() };
        assert_eq!(target.name, "map");
        assert_eq!(target.path.len(), 2);
        assert_eq!(op, AssignOp::Add);
    }

    #[test]
    fn braces_hold_a_map_or_a_block() {
        let StmtKind::Let { value, .. } = one("let m = {name: \"x\", 'a b': 2}") else { panic!() };
        assert!(matches!(&value.first.stages[0], Stage::Expr(Expr::Map(entries)) if entries.len() == 2));
        let c = command("where { $it > 2 }");
        assert!(matches!(&c.args[0].parts[0], WordPart::Expr(Expr::Block(_))));
    }

    #[test]
    fn text_left_open_is_incomplete_so_the_prompt_asks_for_more() {
        for source in ["if true {", "echo \"abc", "echo (1 +", "let x = [1,"] {
            let error = parse(source).unwrap_err();
            assert!(error.incomplete, "{source}: {error:?}");
        }
        let error = parse("echo a }").unwrap_err();
        assert!(!error.incomplete);
        assert_eq!((error.line, error.column), (1, 8));
    }

    #[test]
    fn text_after_a_value_says_how_to_run_it() {
        assert!(parse("\"./my tool\" --help").unwrap_err().message.contains("run <name>"));
        assert!(parse("echo a & echo b").unwrap_err().message.contains("background"));
    }

    #[test]
    fn errors_name_what_the_place_needs() {
        let error = parse("ls | 'open").unwrap_err();
        assert!(error.message.contains("needs a command after '|'"), "{error:?}");
        assert!(parse("ls | &").unwrap_err().message.contains("background"));
        // (`for x in` at the end of the text may go on, at the prompt)
        assert!(parse("for x in").unwrap_err().incomplete);
        assert_eq!(parse("for x of y {}").unwrap_err().message, "needs 'in' after the for loop's name");
        assert!(parse("let m = {a: 1, b::c}").unwrap_err().message.contains("'::'"));
    }

    #[test]
    fn double_quotes_fill_in_and_escape() {
        let StmtKind::Chain(chain) = one(r#""a $b ${c.d} $(e) \$f \n C:\Users""#) else { panic!() };
        let Stage::Expr(Expr::Str(parts)) = &chain.first.stages[0] else { panic!() };
        assert!(matches!(&parts[1], StrPart::Var(v) if v.name == "b"));
        assert!(matches!(&parts[3], StrPart::Var(v) if v.name == "c" && v.path.len() == 1));
        assert!(matches!(&parts[5], StrPart::Sub(_)));
        assert!(matches!(&parts[6], StrPart::Text(t) if t == " $f \n C:\\Users"));
    }

    #[test]
    fn deep_nesting_is_refused_not_overflowed() {
        for open in ["(", "[", "!", "$(", "{a: ", "\"$(", "-(", "$x["] {
            let error = parse(&format!("let x = {}", open.repeat(100_000))).unwrap_err();
            assert!(error.message.contains("nests deeper"), "{open}: {error:?}");
            assert!(!error.incomplete, "{open}");
        }
        let allowed = format!("let x = {}1{}", "(".repeat(MAX_DEPTH / 2 - 1), ")".repeat(MAX_DEPTH / 2 - 1));
        assert!(parse(&allowed).is_ok());
        // (A long run of operators nests each in the next, as deep as brackets would)
        for op in [" + 1", " * 1"] {
            let error = parse(&format!("let x = 1{}", op.repeat(100_000))).unwrap_err();
            assert!(error.message.contains("nests deeper"), "{op}: {error:?}");
        }
        assert!(parse(&format!("let x = 1{}", " + 1".repeat(MAX_DEPTH / 2))).is_ok());
    }

    /// Every kind of nesting, as deep as it may go, is read on the stack a thread usually has (2 MB), on Linux
    /// with a quarter to spare: macOS takes more for the same text (CI's overflowed at 80 nested ifs where Linux
    /// didn't, 2026-12-15).
    #[test]
    fn the_deepest_nesting_is_read_on_a_threads_usual_stack() {
        let read = || {
            for (open, close) in [
                ("if true {\n", "\n}"),
                ("if false { } else {\n", "\n}"),
                ("for x in $y {\n", "\n}"),
                ("while true {\n", "\n}"),
                ("loop {\n", "\n}"),
                ("switch $x { default {\n", "\n} }"),
                ("fn f() {\n", "\n}"),
                ("try {\n", "\n} catch { }"),
                ("let x = $(", ")"),
                ("export X=$(", ")"),
                ("return (", ")"),
                ("echo \"$(", ")\""),
                ("echo {\"$(echo ", ")\"}"),
                ("echo {a: $(", ")}"),
                ("each { ", " }"),
            ] {
                let nested = |depth: usize| parse(&format!("{}echo x{}", open.repeat(depth), close.repeat(depth)));
                let deepest = (1..=MAX_DEPTH + 1).find(|&depth| nested(depth).is_err()).expect("a limit") - 1;
                assert!(deepest >= MAX_DEPTH / 5, "{open}: {deepest}");
                assert!(nested(deepest + 1).unwrap_err().message.contains("nests deeper"), "{open}: {:?}", nested(deepest + 1));
            }
        };
        let stack = if cfg!(target_os = "linux") { 1536 * 1024 } else { 2 * 1024 * 1024 };
        std::thread::Builder::new().stack_size(stack).spawn(read).unwrap().join().unwrap();
    }

    /// The work reading `source` takes: the tokens read.
    fn work(source: &str) -> usize {
        let mut parser = Parser::new(source);
        parser.statements(None).unwrap_or_else(|e| panic!("{e}"));
        parser.lex.work()
    }

    #[test]
    fn nested_ifs_are_read_in_time_that_grows_with_their_text() {
        let nested = |depth: usize| format!("{}echo x{}", "if true {\n".repeat(depth), "\n}".repeat(depth));
        // (Four times as deep is about four times the work, not sixteen or sixty-four)
        let (small, large) = (work(&nested(20)), work(&nested(80)));
        assert!(large < small * 5, "20 deep took {small}, 80 deep {large}");
    }

    #[test]
    fn maps_with_braces_in_quoted_keys_are_read_once() {
        // (Each `{` once read its quoted key, `$(...)` and all, then read it all again as a block: twice per level)
        let depth = 30;
        let source = format!("echo {}x{}", "{\"$(echo ".repeat(depth), ")\"}".repeat(depth));
        assert!(parse(&source).is_ok(), "{:?}", parse(&source).err());
    }
}
