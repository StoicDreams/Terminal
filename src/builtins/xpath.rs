//! XPath over XML, as Select-Xml asks it: location paths (`/a/b`, `//b`, `*`, `@name`, `text()`, `.`) with
//! predicates (positions, `last()`, comparisons, `contains()`, `starts-with()`, `not()`, `and`, `or`).

use super::clixml::Element;

/// What a path finds: an element, one of an element's attributes, or a piece of text.
#[derive(Clone, Debug)]
pub enum Hit<'a> {
    Element(&'a Element),
    Attribute(&'a Element, usize),
    Text(String),
}

impl Hit<'_> {
    /// Its text: an element's every piece of text in order, an attribute's value.
    pub fn text(&self) -> String {
        match self {
            Hit::Element(e) => inner_text(e),
            Hit::Attribute(e, at) => e.attributes[*at].1.clone(),
            Hit::Text(t) => t.clone(),
        }
    }
}

/// An element's text and its children's, in document order.
pub fn inner_text(element: &Element) -> String {
    let mut text = String::new();
    let mut pieces = element.texts.iter().peekable();
    for (i, child) in element.children.iter().enumerate() {
        while let Some((_, piece)) = pieces.next_if(|(before, _)| *before <= i) {
            text.push_str(piece);
        }
        text.push_str(&inner_text(child));
    }
    pieces.for_each(|(_, piece)| text.push_str(piece));
    text
}

/// An element as XML, as .NET's OuterXml writes it.
pub fn outer_xml(element: &Element) -> String {
    let attributes: String = element.attributes.iter().map(|(n, v)| format!(" {n}=\"{}\"", super::clixml::xml_escape(v).replace('"', "&quot;"))).collect();
    let inner = inner_xml(element);
    if inner.is_empty() && element.children.is_empty() { format!("<{}{attributes} />", element.name) } else { format!("<{}{attributes}>{inner}</{}>", element.name, element.name) }
}

/// What's inside an element, as XML.
pub fn inner_xml(element: &Element) -> String {
    let mut text = String::new();
    let mut pieces = element.texts.iter().peekable();
    for (i, child) in element.children.iter().enumerate() {
        while let Some((_, piece)) = pieces.next_if(|(before, _)| *before <= i) {
            text.push_str(&super::clixml::xml_escape(piece));
        }
        text.push_str(&outer_xml(child));
    }
    pieces.for_each(|(_, piece)| text.push_str(&super::clixml::xml_escape(piece)));
    text
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Slash,
    DoubleSlash,
    Name(String),
    At,
    Dot,
    Star,
    Open,
    Close,
    LParen,
    RParen,
    Comma,
    Op(String),
    Text(String),
    Number(f64),
}

fn tokens(path: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = path.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\t' | '\n' | '\r' => i += 1,
            '/' if chars.get(i + 1) == Some(&'/') => {
                out.push(Token::DoubleSlash);
                i += 2;
            }
            '/' => {
                out.push(Token::Slash);
                i += 1;
            }
            '@' => {
                out.push(Token::At);
                i += 1;
            }
            '.' if chars.get(i + 1) == Some(&'.') => return Err("'..' (a parent)".into()),
            '.' if !chars.get(i + 1).is_some_and(char::is_ascii_digit) => {
                out.push(Token::Dot);
                i += 1;
            }
            '*' => {
                out.push(Token::Star);
                i += 1;
            }
            '[' => {
                out.push(Token::Open);
                i += 1;
            }
            ']' => {
                out.push(Token::Close);
                i += 1;
            }
            '(' => {
                out.push(Token::LParen);
                i += 1;
            }
            ')' => {
                out.push(Token::RParen);
                i += 1;
            }
            ',' => {
                out.push(Token::Comma);
                i += 1;
            }
            '=' => {
                out.push(Token::Op("=".into()));
                i += 1;
            }
            '!' | '<' | '>' => {
                let op = if chars.get(i + 1) == Some(&'=') { format!("{c}=") } else { c.to_string() };
                i += op.len();
                out.push(Token::Op(op));
            }
            '\'' | '"' => {
                let end = chars[i + 1..].iter().position(|d| *d == c).ok_or("a quote isn't closed")? + i + 1;
                out.push(Token::Text(chars[i + 1..end].iter().collect()));
                i = end + 1;
            }
            _ if c.is_ascii_digit() || c == '.' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                out.push(Token::Number(chars[start..i].iter().collect::<String>().parse().map_err(|_| "a number it can't read")?));
            }
            _ if c.is_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '-' | '.' | ':')) {
                    i += 1;
                }
                out.push(Token::Name(chars[start..i].iter().collect()));
            }
            other => return Err(format!("'{other}'")),
        }
    }
    Ok(out)
}

/// A predicate's value.
#[derive(Clone, Debug)]
enum Val {
    Nodes(Vec<String>),
    Text(String),
    Number(f64),
    Bool(bool),
}

impl Val {
    fn truth(&self) -> bool {
        match self {
            Val::Nodes(n) => !n.is_empty(),
            Val::Text(t) => !t.is_empty(),
            Val::Number(n) => *n != 0.0,
            Val::Bool(b) => *b,
        }
    }

    fn text(&self) -> String {
        match self {
            Val::Nodes(n) => n.first().cloned().unwrap_or_default(),
            Val::Text(t) => t.clone(),
            Val::Number(n) => crate::value::float_text(*n),
            Val::Bool(b) => b.to_string(),
        }
    }
}

struct Parser<'t> {
    tokens: &'t [Token],
    at: usize,
    /// How many expressions (brackets, parentheses, a function's arguments) it's inside
    depth: usize,
}

/// How deeply a path's expressions may nest: each is read a level deeper, so a hostile path can't run the stack out.
const MAX_NESTING: usize = 64;

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn next(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.at).cloned();
        self.at += 1;
        t
    }

    fn expect(&mut self, token: Token) -> Result<(), String> {
        if self.next() == Some(token.clone()) { Ok(()) } else { Err(format!("{token:?} missing")) }
    }

    /// A location path from the context nodes.
    fn path<'a>(&mut self, context: Vec<Hit<'a>>, root: &'a Element) -> Result<Vec<Hit<'a>>, String> {
        let mut nodes = context;
        let mut first = true;
        loop {
            let deep = match self.peek() {
                Some(Token::Slash) if first => {
                    self.next();
                    nodes = vec![Hit::Element(root)];
                    if !matches!(self.peek(), Some(Token::Name(_) | Token::Star | Token::At | Token::Dot)) {
                        return Ok(nodes);
                    }
                    false
                }
                Some(Token::DoubleSlash) if first => {
                    self.next();
                    nodes = vec![Hit::Element(root)];
                    true
                }
                Some(Token::Slash) => {
                    self.next();
                    false
                }
                Some(Token::DoubleSlash) => {
                    self.next();
                    true
                }
                _ if first => false,
                _ => return Ok(nodes),
            };
            first = false;
            nodes = self.step(&nodes, deep, root)?;
        }
    }

    fn step<'a>(&mut self, context: &[Hit<'a>], deep: bool, root: &'a Element) -> Result<Vec<Hit<'a>>, String> {
        enum Test {
            Element(Option<String>),
            Attribute(Option<String>),
            Text,
            Node,
            Myself,
        }
        let test = match self.next() {
            Some(Token::Dot) => Test::Myself,
            Some(Token::Star) => Test::Element(None),
            Some(Token::At) => match self.next() {
                Some(Token::Star) => Test::Attribute(None),
                Some(Token::Name(n)) => Test::Attribute(Some(n)),
                _ => return Err("an attribute without a name".into()),
            },
            Some(Token::Name(n)) if self.peek() == Some(&Token::LParen) && (n == "text" || n == "node") => {
                self.next();
                self.expect(Token::RParen)?;
                if n == "text" { Test::Text } else { Test::Node }
            }
            Some(Token::Name(n)) => Test::Element(Some(n)),
            other => return Err(format!("a step it can't read ({other:?})")),
        };
        let predicates_start = self.at;
        let mut found = Vec::new();
        for hit in context {
            let Hit::Element(element) = hit else { continue };
            // (With //, the element itself and every element below it)
            let mut owners = vec![*element];
            if deep {
                let mut at = 0;
                while at < owners.len() {
                    let more: Vec<&Element> = owners[at].children.iter().collect();
                    owners.extend(more);
                    at += 1;
                }
            }
            for owner in owners {
                let mut step: Vec<Hit<'a>> = match &test {
                    Test::Myself => vec![Hit::Element(owner)],
                    Test::Element(name) => owner.children.iter().filter(|c| name.as_ref().is_none_or(|n| *n == c.name)).map(Hit::Element).collect(),
                    Test::Attribute(name) => owner.attributes.iter().enumerate().filter(|(_, (n, _))| name.as_ref().is_none_or(|w| w == n)).map(|(i, _)| Hit::Attribute(owner, i)).collect(),
                    Test::Text => owner.texts.iter().map(|(_, t)| Hit::Text(t.clone())).collect(),
                    Test::Node => owner.children.iter().map(Hit::Element).collect(),
                };
                self.at = predicates_start;
                while self.peek() == Some(&Token::Open) {
                    self.next();
                    let start = self.at;
                    let size = step.len();
                    let mut kept = Vec::new();
                    for (i, hit) in step.into_iter().enumerate() {
                        self.at = start;
                        let value = self.or(&hit, i + 1, size, root)?;
                        let keep = match value {
                            Val::Number(n) => n == (i + 1) as f64,
                            other => other.truth(),
                        };
                        if keep {
                            kept.push(hit);
                        }
                    }
                    if size == 0 {
                        self.skip_predicate()?;
                    }
                    self.expect(Token::Close)?;
                    step = kept;
                }
                found.extend(step);
            }
        }
        // (No element to test them on: the predicates are passed over)
        if self.at == predicates_start {
            while self.peek() == Some(&Token::Open) {
                self.next();
                self.skip_predicate()?;
                self.expect(Token::Close)?;
            }
        }
        Ok(found)
    }

    /// Moves past a predicate's tokens, to its closing bracket.
    fn skip_predicate(&mut self) -> Result<(), String> {
        let mut depth = 0;
        while let Some(token) = self.peek() {
            match token {
                Token::Open => depth += 1,
                Token::Close if depth == 0 => return Ok(()),
                Token::Close => depth -= 1,
                _ => {}
            }
            self.next();
        }
        Err("a predicate isn't closed".into())
    }

    fn or<'a>(&mut self, hit: &Hit<'a>, position: usize, size: usize, root: &'a Element) -> Result<Val, String> {
        if self.depth >= MAX_NESTING {
            return Err(format!("expressions nested deeper than {MAX_NESTING}"));
        }
        self.depth += 1;
        let mut value = self.and(hit, position, size, root)?;
        while matches!(self.peek(), Some(Token::Name(n)) if n == "or") {
            self.next();
            let right = self.and(hit, position, size, root)?;
            value = Val::Bool(value.truth() || right.truth());
        }
        self.depth -= 1;
        Ok(value)
    }

    fn and<'a>(&mut self, hit: &Hit<'a>, position: usize, size: usize, root: &'a Element) -> Result<Val, String> {
        let mut value = self.compare(hit, position, size, root)?;
        while matches!(self.peek(), Some(Token::Name(n)) if n == "and") {
            self.next();
            let right = self.compare(hit, position, size, root)?;
            value = Val::Bool(value.truth() && right.truth());
        }
        Ok(value)
    }

    fn compare<'a>(&mut self, hit: &Hit<'a>, position: usize, size: usize, root: &'a Element) -> Result<Val, String> {
        let left = self.value(hit, position, size, root)?;
        let Some(Token::Op(op)) = self.peek().cloned() else { return Ok(left) };
        self.next();
        let right = self.value(hit, position, size, root)?;
        let lefts = match &left {
            Val::Nodes(n) => n.clone(),
            other => vec![other.text()],
        };
        let numeric = matches!(left, Val::Number(_)) || matches!(right, Val::Number(_)) || matches!(op.as_str(), "<" | ">" | "<=" | ">=");
        let right_text = right.text();
        let test = |l: &String| -> bool {
            if numeric {
                let (a, b) = (l.trim().parse::<f64>().unwrap_or(f64::NAN), right_text.trim().parse::<f64>().unwrap_or(f64::NAN));
                match op.as_str() {
                    "=" => a == b,
                    "!=" => a != b,
                    "<" => a < b,
                    ">" => a > b,
                    "<=" => a <= b,
                    _ => a >= b,
                }
            } else if op == "=" {
                *l == right_text
            } else {
                *l != right_text
            }
        };
        Ok(Val::Bool(lefts.iter().any(test)))
    }

    fn value<'a>(&mut self, hit: &Hit<'a>, position: usize, size: usize, root: &'a Element) -> Result<Val, String> {
        match self.peek().cloned() {
            Some(Token::Text(t)) => {
                self.next();
                Ok(Val::Text(t))
            }
            Some(Token::Number(n)) => {
                self.next();
                Ok(Val::Number(n))
            }
            Some(Token::Name(name)) if self.tokens.get(self.at + 1) == Some(&Token::LParen) && name != "text" && name != "node" => {
                self.next();
                self.next();
                let mut args = Vec::new();
                while self.peek() != Some(&Token::RParen) {
                    args.push(self.or(hit, position, size, root)?);
                    if self.peek() == Some(&Token::Comma) {
                        self.next();
                    }
                }
                self.next();
                let arg = |i: usize| args.get(i).map(Val::text).unwrap_or_default();
                Ok(match name.as_str() {
                    "last" => Val::Number(size as f64),
                    "position" => Val::Number(position as f64),
                    "contains" => Val::Bool(arg(0).contains(&arg(1))),
                    "starts-with" => Val::Bool(arg(0).starts_with(&arg(1))),
                    "not" => Val::Bool(!args.first().is_some_and(Val::truth)),
                    "string" => Val::Text(if args.is_empty() { hit.text() } else { arg(0) }),
                    "normalize-space" => Val::Text((if args.is_empty() { hit.text() } else { arg(0) }).split_whitespace().collect::<Vec<_>>().join(" ")),
                    "count" => Val::Number(match args.first() {
                        Some(Val::Nodes(n)) => n.len() as f64,
                        _ => 0.0,
                    }),
                    "true" => Val::Bool(true),
                    "false" => Val::Bool(false),
                    other => return Err(format!("the function {other}()")),
                })
            }
            Some(Token::LParen) => {
                self.next();
                let value = self.or(hit, position, size, root)?;
                self.expect(Token::RParen)?;
                Ok(value)
            }
            Some(_) => {
                let found = self.path(vec![hit.clone()], root)?;
                Ok(Val::Nodes(found.iter().map(Hit::text).collect()))
            }
            None => Err("a predicate ends too soon".into()),
        }
    }
}

/// What an XPath finds in a document (whose root element is `document`'s child), or why it can't be read.
pub fn select<'a>(document: &'a Element, path: &str) -> Result<Vec<Hit<'a>>, String> {
    let tokens = tokens(path).map_err(|what| format!("'{path}' has {what}, which Proxy Terminal's XPath doesn't read"))?;
    let mut parser = Parser { tokens: &tokens, at: 0, depth: 0 };
    let found = parser.path(vec![Hit::Element(document)], document).map_err(|what| format!("'{path}' has {what}, which Proxy Terminal's XPath doesn't read"))?;
    if parser.at < tokens.len() {
        return Err("Expression must evaluate to a node-set.".into());
    }
    // (The document itself isn't a node a path finds)
    Ok(found.into_iter().filter(|h| !matches!(h, Hit::Element(e) if std::ptr::eq(*e, document))).collect())
}

#[cfg(test)]
#[path = "xpath_tests.rs"]
mod tests;
