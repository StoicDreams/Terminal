//! .NET types and the cmdlets beyond the usual ones, as Proxy Terminal's values and built-in commands: collections
//! kept in variables, regular expressions, dates, versions, processes, web requests and the like.

use super::*;

/// What a variable was made as, so its methods mean what they did.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// List, ArrayList and the like; `generic` for List[T] and the others whose Remove says whether it removed
    /// (ArrayList's Add gives the new item's index, and its Remove nothing)
    List { generic: bool },
    Queue,
    Stack,
    /// HashSet and SortedSet, comparing text ignoring case when made so
    Set { ignore_case: bool },
    /// StringBuilder: text added to
    Builder,
    /// Dictionary and Hashtable; `generic` for Dictionary[K, V] and the others whose Remove says whether it removed
    Dict { generic: bool },
    /// A regular expression, kept as its pattern
    Regex { ignore_case: bool },
    /// A hash algorithm made with Create(), or a keyed one (HMACSHA256) with its Key
    Hasher(String),
    /// A [ref] parameter: the variable it refers to, by name
    Ref,
    /// A TcpListener, which is given a free port
    Listener,
    /// WScript.Shell, which makes Windows' shortcuts
    ComShell,
    /// A Windows shortcut being made, saved with Save()
    Shortcut,
    /// A date: [datetime], Get-Date and the like
    Date,
    /// A ProcessStartInfo, whose Environment is a dictionary of the program's whole environment
    StartInfo,
    /// A job Start-Job or Start-ThreadJob started, whose State is read as it is now
    Job,
    /// A Stopwatch, whose time is read as it is now
    Stopwatch,
}

/// Whether an expression is a member of a variable (`$PSStyle.Formatting.Error`), however deep.
pub fn rooted_at(expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::Var(v) => v.name.eq_ignore_ascii_case(name),
        Expr::Member(inner, _) | Expr::Index(inner, _) => rooted_at(inner, name),
        _ => false,
    }
}

/// The ANSI code a $PSStyle member gives: its colors, Bold, Reset and the like ($PSStyle.Foreground.Red).
fn ps_style(path: &[String]) -> String {
    let color = |name: &str, base: u8| -> Option<u8> {
        let name = name.to_lowercase();
        let (bright, name) = match name.strip_prefix("bright") {
            Some(rest) => (true, rest.to_string()),
            None => (false, name),
        };
        let at = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"].iter().position(|c| *c == name)? as u8;
        Some(base + at + if bright { 60 } else { 0 })
    };
    let code = match path.iter().map(|p| p.to_lowercase()).collect::<Vec<_>>().as_slice() {
        [one] => match one.as_str() {
            "reset" => "0".to_string(),
            "bold" => "1".into(),
            "boldoff" => "22".into(),
            "dim" => "2".into(),
            "dimoff" => "22".into(),
            "italic" => "3".into(),
            "italicoff" => "23".into(),
            "underline" => "4".into(),
            "underlineoff" => "24".into(),
            "blink" => "5".into(),
            "blinkoff" => "25".into(),
            "reverse" => "7".into(),
            "reverseoff" => "27".into(),
            "hidden" => "8".into(),
            "hiddenoff" => "28".into(),
            "strikethrough" => "9".into(),
            "strikethroughoff" => "29".into(),
            _ => return String::new(),
        },
        [group, name] if group == "foreground" => match color(name, 30) {
            Some(c) => c.to_string(),
            None => return String::new(),
        },
        [group, name] if group == "background" => match color(name, 40) {
            Some(c) => c.to_string(),
            None => return String::new(),
        },
        [group, name] if group == "formatting" => match name.as_str() {
            "error" => "31;1".into(),
            "warning" | "verbose" | "debug" => "33;1".into(),
            "tableheader" | "formataccent" => "32;1".into(),
            "erroraccent" => "36;1".into(),
            _ => return String::new(),
        },
        _ => return String::new(),
    };
    format!("\u{1b}[{code}m")
}

/// A type's own name: without its namespace or generic arguments, in small letters.
pub fn short_type(ty: &str) -> String {
    let base = ty.split('[').next().unwrap_or(ty);
    base.rsplit('.').next().unwrap_or(base).to_lowercase()
}

/// A method's name as .NET writes it, for `dotnet-string`'s failures.
pub(super) fn method_name(lower: &str) -> &'static str {
    match lower {
        "substring" => "Substring",
        "remove" => "Remove",
        "insert" => "Insert",
        "indexof" => "IndexOf",
        "lastindexof" => "LastIndexOf",
        "padleft" => "PadLeft",
        "padright" => "PadRight",
        _ => "Replace",
    }
}

/// `list`'s `--of` for a typed array (`int[]` is ``System.Int32[]``), so it's named as its type.
fn array_of(ty: &str) -> String {
    let element = ty.trim_end_matches("[]");
    format!(" --of {}", quote(&format!("{}[]", crate::value::dotnet_type_name(element))))
}

/// `list`'s `--of` for a collection a type names (``System.Collections.Generic.List`1[System.Int32]``), when it's one.
fn collection_of(ty: &str) -> String {
    crate::value::collection_type(ty).map(|t| format!(" --of {}", quote(&t))).unwrap_or_default()
}

/// What a type makes, when it's one the translation keeps in a variable.
/// Whether a type is .NET's Stopwatch.
pub fn is_stopwatch(ty: &str) -> bool {
    matches!(ty.to_lowercase().trim_start_matches("system.").trim_start_matches("diagnostics."), "stopwatch")
}

pub fn kind_of_type(ty: &str, args: &[Expr]) -> Option<Kind> {
    let ignore = args.iter().any(|a| matches!(a, Expr::Static(_, n) if n.to_lowercase().contains("ignorecase")));
    let generic = ty.contains('[');
    Some(match short_type(ty).as_str() {
        "list" | "arraylist" | "linkedlist" | "collection" | "observablecollection" | "concurrentbag" => Kind::List { generic },
        "queue" | "concurrentqueue" => Kind::Queue,
        "stack" | "concurrentstack" => Kind::Stack,
        "hashset" | "sortedset" => Kind::Set { ignore_case: ignore },
        "stringbuilder" => Kind::Builder,
        "dictionary" | "sorteddictionary" | "hashtable" | "ordereddictionary" | "concurrentdictionary" | "sortedlist" => Kind::Dict { generic },
        "regex" => Kind::Regex { ignore_case: ignore || args.iter().skip(1).any(|a| matches!(a, Expr::Static(_, n) if n.eq_ignore_ascii_case("IgnoreCase"))) },
        h @ ("hmacsha256" | "hmacsha512" | "hmacsha384" | "hmacsha1" | "hmacmd5") => Kind::Hasher(h.to_string()),
        "tcplistener" => Kind::Listener,
        "processstartinfo" => Kind::StartInfo,
        _ => return None,
    })
}

/// A regex's options as given ([RegexOptions]::IgnoreCase, or 'IgnoreCase' text): whether they ignore case.
fn ignores_case(options: Option<&Expr>) -> bool {
    match options {
        Some(Expr::Static(_, name)) => name.eq_ignore_ascii_case("IgnoreCase"),
        Some(Expr::Binary(l, _, r)) => ignores_case(Some(l)) || ignores_case(Some(r)),
        Some(other) => literal_text(other).is_some_and(|t| t.to_lowercase().contains("ignorecase")),
        None => false,
    }
}

/// Text that is a variable then only redirections (`"$Command 2>&1"`): the variable and the redirections.
fn block_with_redirects(expr: &Expr) -> Option<(String, String)> {
    let Expr::Str { parts, expandable: true } = expr else { return None };
    let (StrPart::Var(var), rest) = parts.split_first()? else { return None };
    if var.scope.is_some() {
        return None;
    }
    let text: String = rest.iter().map(|p| if let StrPart::Text(t) = p { Some(t.as_str()) } else { None }).collect::<Option<Vec<_>>>()?.concat();
    let redirects = text.split_whitespace().all(|w| matches!(w, "2>&1" | "*>&1" | "3>&1" | "4>&1" | "5>&1" | "6>&1"));
    redirects.then(|| (var.name.clone(), if text.trim().is_empty() { String::new() } else { " 2>&1".to_string() }))
}

/// A wildcard's special characters, as a regex in Proxy Terminal's single quotes: ` * ? [ ].
const WILDCARD_SPECIAL: &str = "'([`*?\\[\\]])'";

/// Text with a wildcard's escapes taken out: `` `* `` read as `*`, and the like.
pub(super) fn unescaped_wildcard(text: &str) -> String {
    format!("(str {text}) | replace -r '`([`*?\\[\\]])' '$1'")
}

/// The methods that change the collection or text builder they're called on.
const CHANGING: &[&str] = &["add", "remove", "append", "appendline", "insert", "clear", "enqueue", "dequeue", "push", "pop", "addrange", "removeat", "sort", "reverse", "removeall", "set_item"];

/// Whether a function's body changes what a parameter holds, rather than the variable alone (`$p.Add(x)`,
/// `$p['k'] = v`, `$p.Name = v`): PowerShell's objects are shared, so the caller sees that.
pub fn mutates(block: &Block, name: &str) -> bool {
    block.stmts.iter().any(|s| stmt_mutates(&s.kind, name))
}

fn stmt_mutates(kind: &K, name: &str) -> bool {
    let rooted_path = |e: &Expr| matches!(e, Expr::Member(..) | Expr::Index(..)) && rooted_at(e, name);
    match kind {
        K::Assign { target, value, .. } => rooted_path(target) || value_mutates(value, name),
        K::Chain(chain) => chain_mutates(chain, name),
        K::If { clauses, otherwise } => {
            clauses.iter().any(|(c, b)| chain_mutates(c, name) || mutates(b, name)) || otherwise.as_ref().is_some_and(|b| mutates(b, name))
        }
        K::Foreach { items, body, .. } => chain_mutates(items, name) || mutates(body, name),
        K::For { init, cond, step, body } => {
            init.as_ref().is_some_and(|s| stmt_mutates(&s.kind, name))
                || cond.as_ref().is_some_and(|c| chain_mutates(c, name))
                || step.as_ref().is_some_and(|s| stmt_mutates(&s.kind, name))
                || mutates(body, name)
        }
        K::While { cond, body } | K::Do { cond, body, .. } => chain_mutates(cond, name) || mutates(body, name),
        K::Switch { value, cases, .. } => chain_mutates(value, name) || cases.iter().any(|(_, b)| mutates(b, name)),
        K::Try { body, catch, finally } => mutates(body, name) || [catch, finally].into_iter().flatten().any(|b| mutates(b, name)),
        K::Phase(_, b) | K::Trap(b) => mutates(b, name),
        K::Throw(Some(c)) | K::Return(Some(c)) | K::Exit(Some(c)) => chain_mutates(c, name),
        _ => false,
    }
}

fn value_mutates(value: &Value, name: &str) -> bool {
    match value {
        Value::Chain(chain) => chain_mutates(chain, name),
        Value::Stmt(s) => stmt_mutates(&s.kind, name),
    }
}

fn chain_mutates(chain: &Chain, name: &str) -> bool {
    std::iter::once(&chain.first).chain(chain.rest.iter().map(|(_, p)| p)).any(|pipeline| {
        pipeline.elements.iter().any(|element| match element {
            Element::Expr(e, _) => expr_mutates(e, name),
            Element::Command(c) => {
                c.args.iter().any(|a| match a {
                    Arg::Value(e) | Arg::Param(_, Some(e)) => expr_mutates(e, name),
                    Arg::Param(_, None) => false,
                }) || matches!(&c.call, Call::Amp(e) if expr_mutates(e, name))
            }
        })
    })
}

fn expr_mutates(expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::Invoke(target, method, args) => {
            (rooted_at(target, name) && CHANGING.contains(&method.to_lowercase().as_str())) || expr_mutates(target, name) || args.iter().any(|a| expr_mutates(a, name))
        }
        Expr::Paren(value) => value_mutates(value, name),
        Expr::Sub(b) | Expr::SubArray(b) | Expr::ScriptBlock(b) => mutates(b, name),
        Expr::Cast(_, e) | Expr::Unary(_, e) | Expr::Postfix(e, _) | Expr::Member(e, _) => expr_mutates(e, name),
        Expr::Binary(l, _, r) | Expr::Index(l, r) => expr_mutates(l, name) || expr_mutates(r, name),
        Expr::Array(items) => items.iter().any(|i| expr_mutates(i, name)),
        Expr::StaticInvoke(_, _, args) => args.iter().any(|a| expr_mutates(a, name)),
        Expr::Hash { entries, .. } => entries.iter().any(|(_, v)| value_mutates(v, name)),
        Expr::Ternary(a, b, c) => [a, b, c].iter().any(|e| expr_mutates(e, name)),
        _ => false,
    }
}

/// A regex given as a value: [regex]'pattern', [regex]::new('pattern', options), or a variable made as one. Its
/// pattern's expression and whether it ignores case.
fn regex_of<'a>(emitter: &Emitter, expr: &'a Expr) -> Option<(Option<&'a Expr>, bool)> {
    match expr {
        Expr::Cast(ty, inner) if short_type(ty) == "regex" => Some((Some(inner), false)),
        Expr::StaticInvoke(ty, method, args) if short_type(ty) == "regex" && method.eq_ignore_ascii_case("new") && !args.is_empty() => {
            Some((Some(&args[0]), ignores_case(args.get(1))))
        }
        Expr::Paren(value) => match value.as_ref() {
            Value::Chain(chain) => single_expr(chain).and_then(|e| regex_of(emitter, e)),
            Value::Stmt(_) => None,
        },
        other => match emitter.kind_of(other) {
            Some(Kind::Regex { ignore_case }) => Some((None, ignore_case)),
            _ => None,
        },
    }
}

impl Emitter {
    /// Members that aren't a value's own field: $PSStyle's codes, .GetType()'s Name, a [ref]'s Value.
    pub(super) fn typed_member(&mut self, target: &Expr, lower: &str) -> Option<Ex> {
        // (A job's state is as it is now, not as when it started)
        // (A stopwatch's time is as it is now)
        if self.kind_of(target) == Some(Kind::Stopwatch) && matches!(lower, "elapsed" | "elapsedmilliseconds" | "isrunning") {
            let watch = self.word(target);
            let what = match lower {
                "elapsed" => "elapsed",
                "elapsedmilliseconds" => "ms",
                _ => "running",
            };
            return Some(Ex::atom(format!("(stopwatch {what} {watch})")));
        }
        if self.kind_of(target) == Some(Kind::Job) && matches!(lower, "state" | "hasmoredata") {
            let job = self.word(target);
            let field = if lower == "state" { "State" } else { "HasMoreData" };
            return Some(Ex::atom(format!("(job get --id {job}.Id).{field}")));
        }
        if rooted_at(target, "psstyle") {
            let mut path = vec![lower.to_string()];
            let mut at = target;
            while let Expr::Member(inner, name) = at {
                path.insert(0, name.clone());
                at = inner;
            }
            // (A member of a code itself, its Length: the code's text's member)
            let code = ps_style(&path);
            if code.is_empty() && path.len() > 1 && !ps_style(&path[..path.len() - 1]).is_empty() {
                return None;
            }
            return Some(Ex::atom(quote(&code)));
        }
        if let Expr::Invoke(inner, method, args) = target
            && method.eq_ignore_ascii_case("GetType")
            && args.is_empty()
        {
            // (GetType on $null fails as any method there does)
            let value = self.value_word(inner);
            let value = if may_be_null(inner) { format!("(dotnet-target {value})") } else { value };
            return match lower {
                "name" => Some(Ex::atom(format!("(type-name {value})"))),
                "fullname" => Some(Ex::atom(format!("(type-name --full {value})"))),
                _ => {
                    self.problem(format!(".GetType().{lower}"));
                    Some(Ex::atom("null"))
                }
            };
        }
        // (A started process's state, asked of the process while it runs)
        match lower {
            "exitcode" => return Some(Ex::atom(format!("(proc-exit {})", self.word(target)))),
            "hasexited" => return Some(Ex::atom(format!("(proc-exited {})", self.word(target)))),
            "result" => return Some(Ex::atom(format!("(task-result {})", self.word(target)))),
            "processoraffinity" => return Some(Ex::atom(format!("(proc-affinity {})", self.word(target)))),
            _ => {}
        }
        if lower == "value" && self.kind_of(target) == Some(Kind::Ref) {
            let reference = self.expr(target).wrapped();
            return Some(Ex::atom(format!("(ref-get {reference})")));
        }
        // ([Environment]::OSVersion.Platform and VersionString)
        if let Expr::Static(ty, name) = target
            && short_type(ty) == "environment"
            && name.eq_ignore_ascii_case("OSVersion")
        {
            return match lower {
                "platform" => Some(Ex::atom("(if $os == \"windows\" { \"Win32NT\" } else { \"Unix\" })")),
                "versionstring" => Some(Ex::atom("$os")),
                _ => None,
            };
        }
        None
    }

    /// The kind of value a variable holds, when the script made it as one.
    pub(super) fn kind_of(&self, expr: &Expr) -> Option<Kind> {
        match expr {
            Expr::Var(v) if v.scope.is_none() || matches!(v.scope.as_deref(), Some("script" | "global" | "local")) => {
                self.types.get(&self.var_name(&v.name)).cloned()
            }
            // (A ProcessStartInfo's Environment, which its Remove and Add change as a dictionary's)
            Expr::Member(inner, name) if name.eq_ignore_ascii_case("Environment") && self.kind_of(inner) == Some(Kind::StartInfo) => Some(Kind::Dict { generic: true }),
            _ => None,
        }
    }

    /// Notes what an assignment makes, for its variable's methods later.
    pub(super) fn note_kind(&mut self, target: &Expr, value: &Value) {
        let Expr::Var(var) = target else { return };
        let name = self.var_name(&var.name);
        let made = match value {
            Value::Chain(chain) => match single_expr(chain) {
                Some(Expr::StaticInvoke(ty, method, _)) if is_stopwatch(ty) && (method.eq_ignore_ascii_case("startnew") || method.eq_ignore_ascii_case("new")) => Some(Kind::Stopwatch),
                Some(Expr::StaticInvoke(ty, method, args)) if method.eq_ignore_ascii_case("new") => kind_of_type(ty, args),
                Some(Expr::StaticInvoke(ty, method, _)) if method.eq_ignore_ascii_case("create") => {
                    let short = short_type(ty);
                    matches!(short.as_str(), "sha256" | "sha512" | "sha384" | "sha1" | "md5").then(|| Kind::Hasher(short))
                }
                Some(Expr::Cast(ty, _)) if matches!(short_type(ty).as_str(), "datetime" | "datetimeoffset") => Some(Kind::Date),
                Some(Expr::Cast(ty, _)) => kind_of_type(ty, &[]).filter(|k| matches!(k, Kind::Regex { .. } | Kind::List { .. })),
                Some(Expr::Hash { .. }) => Some(Kind::Dict { generic: false }),
                // (Another variable holding the collection: the same one, so its methods are the collection's)
                Some(other @ Expr::Var(_)) => self.kind_of(other),
                Some(Expr::StaticInvoke(ty, method, _)) if short_type(ty) == "datetime" && matches!(method.to_lowercase().as_str(), "parse" | "parseexact") => Some(Kind::Date),
                Some(Expr::Static(ty, name)) if short_type(ty) == "datetime" && matches!(name.to_lowercase().as_str(), "now" | "utcnow" | "today") => Some(Kind::Date),
                Some(Expr::Invoke(on, method, _)) if method.eq_ignore_ascii_case("CreateShortcut") && self.kind_of(on) == Some(Kind::ComShell) => Some(Kind::Shortcut),
                _ => match chain.first.elements.first() {
                    Some(Element::Command(Command { call: Call::Name(n), .. }))
                        if chain.first.elements.len() == 1 && matches!(n.to_lowercase().as_str(), "start-job" | "sajb" | "start-threadjob") =>
                    {
                        Some(Kind::Job)
                    }
                    Some(Element::Command(Command { call: Call::Name(n), args, .. }))
                        if n.eq_ignore_ascii_case("Get-Date") && chain.first.elements.len() == 1 && !args.iter().any(|a| matches!(a, Arg::Param(p, _) if p.to_lowercase().contains("format"))) =>
                    {
                        Some(Kind::Date)
                    }
                    Some(Element::Command(Command { call: Call::Name(n), args, .. })) if n.eq_ignore_ascii_case("New-Object") => {
                        let ty = args.iter().find_map(|a| match a {
                            Arg::Value(v) => literal_text(v),
                            _ => None,
                        });
                        if ty.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("WScript.Shell")) {
                            Some(Kind::ComShell)
                        } else {
                            ty.and_then(|t| kind_of_type(&t, &[]))
                        }
                    }
                    _ => None,
                },
            },
            Value::Stmt(_) => None,
        };
        match made {
            Some(kind) => {
                self.types.insert(name, kind);
            }
            // (A variable given something else is no longer what it was made as)
            None if matches!(value, Value::Chain(_)) && !matches!(self.types.get(&name), Some(Kind::Dict { .. })) => {
                self.types.remove(&name);
            }
            None => {}
        }
    }

    /// A made-up variable name of its own, for the translation's own bookkeeping.
    pub(super) fn made_name(&mut self, what: &str) -> String {
        self.made += 1;
        format!("ps_{what}{}", self.made)
    }

    /// A method of a variable made as a .NET collection, StringBuilder or regex, used for its value.
    pub(super) fn typed_method(&mut self, target: &Expr, lower: &str, args: &[Expr]) -> Option<Ex> {
        // [Text.Encoding]::UTF8.GetBytes(...) and GetString(...)
        if let Expr::Static(ty, encoding) = target
            && short_type(ty) == "encoding"
        {
            let encoding = encoding.to_lowercase();
            let encoding = match encoding.as_str() {
                "utf8" | "default" => "utf8",
                "ascii" => "ascii",
                "unicode" => "unicode",
                _ => return None,
            };
            let word = args.first().map(|a| self.word(a)).unwrap_or_default();
            return match lower {
                "getbytes" => Some(Ex::atom(format!("(bytes --encoding {encoding} {word})"))),
                "getstring" => Some(Ex::atom(format!("(bytes -d --encoding {encoding} {word})"))),
                _ => None,
            };
        }
        // [guid]::NewGuid().ToString('N')
        if let Expr::StaticInvoke(ty, made, none) = target
            && short_type(ty) == "guid"
            && made.eq_ignore_ascii_case("newguid")
            && none.is_empty()
            && lower == "tostring"
        {
            let format = args.first().and_then(literal_text).unwrap_or_else(|| "D".into());
            return Some(Ex::atom(format!("(guid --format {})", quote(&format))));
        }
        // [Security.Cryptography.SHA256]::Create().ComputeHash(...)
        if let Expr::StaticInvoke(ty, made, _) = target
            && made.eq_ignore_ascii_case("create")
            && lower == "computehash"
        {
            let algorithm = short_type(ty);
            let word = args.first().map(|a| self.word(a)).unwrap_or_default();
            return Some(Ex::atom(format!("(hash --bytes -a {algorithm} {word})")));
        }
        // ($process.StandardOutput.ReadToEnd() and its errors' and Async forms)
        if let Expr::Member(process, stream) = target
            && matches!(lower, "readtoend" | "readtoendasync")
            && (stream.eq_ignore_ascii_case("StandardOutput") || stream.eq_ignore_ascii_case("StandardError"))
        {
            let errors = stream.eq_ignore_ascii_case("StandardError");
            let process = self.expr(process).text;
            return Some(Ex::atom(if lower == "readtoend" {
                format!("(proc-output{} {process})", if errors { " --errors" } else { "" })
            } else {
                format!("{{Task: \"{}\", Process: {process}}}", if errors { "errors" } else { "output" })
            }));
        }
        // [Console]::Error.WriteLine(...) and [Console]::Out.WriteLine(...)
        if let Expr::Static(ty, stream) = target
            && short_type(ty) == "console"
            && matches!(lower, "writeline" | "write")
        {
            let word = args.first().map(|a| self.word(a)).unwrap_or_else(|| "\"\"".into());
            let command = if stream.eq_ignore_ascii_case("error") { "eprint" } else { "print" };
            let n = if lower == "write" { " -n" } else { "" };
            return Some(Ex::atom(format!("({command}{n} {word})")));
        }
        // ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(Administrator)
        if lower == "isinrole" {
            return Some(Ex::atom("(is-admin)"));
        }
        // A regex as a value: its Match, Matches, IsMatch, Replace (the first n with a count) and Split
        if let Some((pattern, ignore_case)) = regex_of(self, target)
            && matches!(lower, "match" | "matches" | "ismatch" | "replace" | "split")
        {
            let pattern = match pattern {
                Some(p) => self.expr(p).wrapped(),
                None => self.expr(target).wrapped(),
            };
            let words: Vec<String> = args.iter().map(|a| self.word(a)).collect();
            let i = if ignore_case { " -i" } else { "" };
            let text = args.first().map(|a| self.expr(a).wrapped()).unwrap_or_default();
            return Some(match (lower, args.len()) {
                ("match" | "matches", 1) => Ex::atom(format!("(regex-match{}{i} {pattern} {})", if lower == "matches" { " -a" } else { "" }, words[0])),
                ("ismatch", 1) => Ex::op(format!("{text} =~ {}", if ignore_case { format!("(\"(?i)\" + {pattern})") } else { pattern })),
                ("replace", 2) => Ex::atom(format!("({text} | replace -r{i} {pattern} {})", words[1])),
                ("replace", 3) => Ex::atom(format!("({text} | replace -r{i} --count {} {pattern} {})", words[2], words[1])),
                ("split", 1) => Ex::atom(format!("({text} | split -r {} | list)", if ignore_case { format!("(\"(?i)\" + {pattern})") } else { pattern })),
                _ => return None,
            });
        }
        let kind = self.kind_of(target)?;
        let Expr::Var(var) = target else { return None };
        let name = self.var_name(&var.name);
        let words: Vec<String> = args.iter().map(|a| self.word(a)).collect();
        let first = words.first().cloned().unwrap_or_default();
        Some(match (&kind, lower, args.len()) {
            // (An empty queue's or stack's fails, as .NET's throws)
            (Kind::Queue, "dequeue", 0) => Ex::atom(format!("(dotnet-call Queue.Dequeue 0 var-shift {name})")),
            (Kind::Queue, "peek", 0) => Ex::atom(format!("(dotnet-list Peek-queue ${name})")),
            (Kind::Stack, "pop", 0) => Ex::atom(format!("(dotnet-call Stack.Pop 0 var-pop {name})")),
            (Kind::Stack, "peek", 0) => Ex::atom(format!("(dotnet-list Peek-stack ${name})")),
            (Kind::Set { ignore_case }, "add", 1) => Ex::atom(format!("(var-add-unique{} {name} {first})", if *ignore_case { " -i" } else { "" })),
            (Kind::Set { ignore_case }, "contains", 1) => {
                let item = self.expr(&args[0]).wrapped();
                Ex::op(format!("{item} {} ${name}", if *ignore_case { "ini" } else { "in" }))
            }
            (Kind::Set { ignore_case }, "remove", 1) => Ex::atom(format!("(var-remove{} {name} {first})", if *ignore_case { " -i" } else { "" })),
            (Kind::List { .. } | Kind::Queue | Kind::Stack, "contains", 1) => {
                let item = self.expr(&args[0]).wrapped();
                Ex::op(format!("{item} in ${name}"))
            }
            (Kind::List { .. }, "remove", 1) => Ex::atom(format!("(var-remove {name} {first})")),
            // (ArrayList's Add gives the index the item was added at)
            (Kind::List { generic: false }, "add", 1) => Ex::atom(format!("(var-set {name} += ([{}]); ${name}.count - 1)", self.expr(&args[0]).text)),
            (Kind::List { .. }, "indexof", 1) => Ex::atom(format!("(index-of {first} ${name})")),
            (Kind::List { .. } | Kind::Queue | Kind::Stack | Kind::Set { .. }, "toarray", 0) => Ex::atom(format!("(clone --to-array ${name})")),
            (Kind::Builder, "tostring", 0) => Ex::atom(format!("${name}")),
            (Kind::Dict { .. }, "containskey", 1) => {
                let key = self.expr(&args[0]).wrapped();
                Ex::op(format!("{key} ini ${name}"))
            }
            (Kind::Dict { .. }, "containsvalue", 1) => {
                let item = self.expr(&args[0]).wrapped();
                Ex::op(format!("{item} in ${name}.values"))
            }
            // (A key taken out, ignoring case as the map finds it; whether it was there)
            (Kind::Dict { generic }, "remove", 1) => {
                let key = self.expr(&args[0]).wrapped();
                let was = if *generic { format!("{key} ini ${name}; ") } else { String::new() };
                Ex::atom(format!("({was}var-set {name} = ({{}} + (${name} | pick --exclude {key} \"*\")))"))
            }
            (Kind::Hasher(algorithm), "computehash", 1) if algorithm.starts_with("hmac") => Ex::atom(format!("(hash --bytes -a {algorithm} --key ${name}.Key {first})")),
            (Kind::Hasher(algorithm), "computehash", 1) => Ex::atom(format!("(hash --bytes -a {algorithm} {first})")),
            (Kind::Hasher(_), "dispose", 0) => Ex::atom("null"),
            (Kind::Date, "add", 1) => Ex::atom(format!("(${name} + {})", self.expr(&args[0]).wrapped())),
            (Kind::ComShell, "createshortcut", 1) => Ex::atom(format!("{{ShortcutPath: {}, TargetPath: \"\", Arguments: \"\", WorkingDirectory: \"\", IconLocation: \"\", Description: \"\"}}", self.expr(&args[0]).text)),
            _ => return None,
        })
    }

    /// Whether a changing method gives a value too (a set's Add and Remove, a queue's Dequeue, a stack's Pop), which a
    /// statement then puts out.
    pub(super) fn gives_value(&self, target: &Expr, method: &str) -> bool {
        let lower = method.to_lowercase();
        match self.kind_of(target) {
            Some(Kind::Set { .. }) => matches!(lower.as_str(), "add" | "remove"),
            Some(Kind::List { generic: true } | Kind::Dict { generic: true }) => lower == "remove",
            Some(Kind::List { generic: false }) => lower == "add",
            Some(Kind::Queue) => lower == "dequeue",
            Some(Kind::Stack) => lower == "pop",
            Some(Kind::Date) => true,
            _ => false,
        }
    }

    /// A method used as a statement that changes the variable it's called on: a list's Add, a queue's Enqueue, a
    /// StringBuilder's Append and the like.
    pub(super) fn changing_method(&mut self, target: &Expr, method: &str, args: &[Expr]) -> Option<String> {
        let lower = method.to_lowercase();
        // ($sb.Append(a).Append(b): each added in turn)
        if matches!(lower.as_str(), "append" | "appendline")
            && let Expr::Invoke(inner, inner_method, inner_args) = target
            && matches!(inner_method.to_lowercase().as_str(), "append" | "appendline")
        {
            let first = self.changing_method(inner, inner_method, inner_args)?;
            let mut root = inner.as_ref();
            while let Expr::Invoke(next, _, _) = root {
                root = next;
            }
            let then = self.changing_method(root, method, args)?;
            // (The target checked once, before the first)
            let then = then.split_once("; ").filter(|(c, _)| c.starts_with("dotnet-target --check ")).map_or(then.as_str(), |(_, rest)| rest).to_string();
            return Some(format!("{first}; {then}"));
        }
        let kind = self.kind_of(target);
        // (A date's Add and the like give a new value; they change nothing)
        if matches!(kind, Some(Kind::Date | Kind::Regex { .. } | Kind::Hasher(_) | Kind::Ref | Kind::Listener | Kind::ComShell | Kind::Shortcut)) {
            return None;
        }
        let path = self.target(target)?;
        let items = |s: &mut Self| args.iter().map(|a| s.expr(a).text).collect::<Vec<_>>();
        let set = self.var_set(target)?;
        let text = self.changed(kind.as_ref(), &lower, args, &path, items)?;
        // (A variable, or its part, changed where it is, not as a new one of the function changing it: a .NET
        // collection is the same one in every scope, 2026-12-10: a list a function added to, made in a test file's
        // BeforeAll, was still empty after; and the same one for every variable, item and parameter holding it, so
        // `$c = $crates[$name]; $c.Licences.Add(...)` adds to the crate's list)
        // (A method changing a collection that's $null fails, as PowerShell's does, rather than making one: checked where
        // it could be, as any method's target is)
        let check = if may_be_null(target) { format!("dotnet-target --check ${path}; ") } else { String::new() };
        for op in ["+=", "="] {
            if let Some(rest) = text.strip_prefix(&format!("let {path} {op} ")) {
                return Some(format!("{check}{set} {op} ({rest})"));
            }
        }
        Some(format!("{check}{text}"))
    }

    /// `var-set` with a changing method's target: its variable and the keys and indexes of its part.
    pub(super) fn var_set(&mut self, target: &Expr) -> Option<String> {
        let (name, keys) = self.target_keys(target)?;
        Some(std::iter::once(format!("var-set {name}")).chain(keys).collect::<Vec<_>>().join(" "))
    }

    /// The statement a changing method is, as a `let` of the variable (or its part) it changes.
    fn changed(&mut self, kind: Option<&Kind>, lower: &str, args: &[Expr], path: &str, items: impl Fn(&mut Self) -> Vec<String>) -> Option<String> {
        Some(match (kind, lower, args.len()) {
            (Some(Kind::Set { ignore_case }), "add", 1) => {
                let item = self.word(&args[0]);
                format!("var-add-unique{} {path} {item} | ignore", if *ignore_case { " -i" } else { "" })
            }
            (Some(Kind::Dict { .. }), "remove", 1) => {
                let key = self.expr(&args[0]).wrapped();
                // (Added to an empty map, which keeps it a map of keys: pick's would be an object's)
                format!("let {path} = {{}} + (${path} | pick --exclude {key} \"*\")")
            }
            (Some(Kind::Set { .. } | Kind::List { .. }), "remove", 1) => {
                let item = self.word(&args[0]);
                let i = if matches!(kind, Some(Kind::Set { ignore_case: true })) { " -i" } else { "" };
                format!("var-remove{i} {path} {item} | ignore")
            }
            (Some(Kind::Builder), "append", 1) => format!("let {path} += (str {})", self.expr(&args[0]).wrapped()),
            (Some(Kind::Builder), "appendline", 0) => format!("let {path} += \"\\n\""),
            (Some(Kind::Builder), "appendline", 1) => format!("let {path} += (str {}) + \"\\n\"", self.expr(&args[0]).wrapped()),
            (Some(Kind::Builder), "clear", 0) => format!("let {path} = \"\""),
            // (Past its end fails as .NET's StringBuilder throws)
            (Some(Kind::Builder), "insert", 2) => format!("let {path} = (dotnet-string Insert-builder ${path} {} {})", self.expr(&args[0]).arg(), self.expr(&args[1]).arg()),
            // (A key it has fails, as .NET's Add throws: a generic dictionary's message, else a hashtable's)
            (Some(Kind::Dict { .. }), "add", 2) | (None, "add", 2) => {
                let key = self.expr(&args[0]).arg();
                let value = self.expr(&args[1]).arg();
                let method = if matches!(kind, Some(Kind::Dict { generic: true })) { "Add-dictionary" } else { "Add-hashtable" };
                format!("dotnet-list {method} ${path} {key} {value}")
            }
            (Some(Kind::Dict { .. }), "clear", 0) => format!("let {path} = {{}}"),
            (_, "add" | "enqueue" | "push", 1) => format!("let {path} += [{}]", items(self)[0]),
            (_, "addrange", 1) => format!("let {path} += ({} | list)", self.expr(&args[0]).wrapped()),
            // (On a variable of a kind the translation doesn't know, picked as it runs: text's Insert gives the new
            // text and changes nothing, where a list's puts the item in)
            // (On a variable of a kind the translation doesn't know, picked as it runs: text's Insert gives the new
            // text, a .NET list's puts the item in where it is, and an array's fails, as its size is fixed)
            (None, "insert", 2) => format!("dotnet-string Insert ${path} {} {}", self.expr(&args[0]).arg(), self.expr(&args[1]).arg()),
            (_, "insert", 2) => format!("dotnet-list Insert ${path} {} {}", self.expr(&args[0]).arg(), self.expr(&args[1]).arg()),
            (Some(Kind::List { .. } | Kind::Queue | Kind::Stack | Kind::Set { .. }), "clear", 0) => format!("let {path} = []"),
            (Some(Kind::List { .. }), "sort", 0) => format!("let {path} = (${path} | sort --keep-nulls | list)"),
            (Some(Kind::List { .. }), "reverse", 0) => format!("let {path} = (${path} | reverse | list)"),
            (Some(Kind::List { .. }), "removeat", 1) => format!("dotnet-list RemoveAt ${path} {}", self.expr(&args[0]).arg()),
            (Some(Kind::Queue), "dequeue", 0) => format!("dotnet-call Queue.Dequeue 0 var-shift {path} | ignore"),
            (Some(Kind::Stack), "pop", 0) => format!("dotnet-call Stack.Pop 0 var-pop {path} | ignore"),
            _ => return None,
        })
    }

    /// `$obj | Add-Member -NotePropertyName n -NotePropertyValue v` (or -MemberType NoteProperty -Name n -Value v):
    /// the field set on the variable.
    pub(super) fn add_member(&mut self, target: &Expr, args: &[Arg]) -> Option<String> {
        let b = self.bind(
            "Add-Member",
            args,
            &[p(&["MemberType"]), p(&["Name"]), p(&["Value"]), p(&["NotePropertyName"]), p(&["NotePropertyValue"]), p(&["NotePropertyMembers"]), sw(&["Force"]), sw(&["PassThru"]), p(&["SecondValue"])],
            &["MemberType", "Name", "Value"],
        );
        let path = self.target(target)?;
        if let Some(members) = b.get("NotePropertyMembers").cloned() {
            let members = self.expr(&members).wrapped();
            let passed = if b.has("PassThru") { format!("; ${path}") } else { String::new() };
            return Some(format!("let {path} = ${path} + {members}{passed}"));
        }
        if let Some(kind) = b.get("MemberType").and_then(literal_text)
            && !kind.eq_ignore_ascii_case("NoteProperty")
        {
            self.problem(format!("Add-Member -MemberType {kind}"));
            return Some(String::new());
        }
        let name = b.get("NotePropertyName").or_else(|| b.get("Name")).cloned()?;
        let value = b.get("NotePropertyValue").or_else(|| b.get("Value")).cloned().map(|v| self.expr(&v).text).unwrap_or_else(|| "null".into());
        let key = match literal_text(&name) {
            Some(n) if n.chars().all(|c| c.is_alphanumeric() || c == '_') => format!(".{n}"),
            _ => format!("[{}]", self.expr(&name).text),
        };
        // (-PassThru: the object put out too)
        let passed = if b.has("PassThru") { format!("; ${path}") } else { String::new() };
        Some(format!("let {path}{key} = {value}{passed}"))
    }

    /// The other cmdlets.
    pub(super) fn more_cmdlet(&mut self, lower: &str, args: &[Arg], redirects: &str) -> Option<Option<Vec<String>>> {
        let one = |text: String| Some(Some(vec![text]));
        let quiet = |b: &Bound| if b.quiet { " 2> /dev/null" } else { "" };
        match lower {
            "set-clipboard" | "scb" => {
                let b = self.bind("Set-Clipboard", args, &[p(&["Value"]), sw(&["Append"]), sw(&["PassThru"])], &["Value"]);
                if b.has("PassThru") {
                    self.problem("Set-Clipboard -PassThru");
                }
                let append = if b.has("Append") { " -a" } else { "" };
                let value = b.get("Value").cloned().map(|v| format!(" {}", self.word(&v))).unwrap_or_default();
                one(format!("clip{append}{value}{}{redirects}", quiet(&b)))
            }
            "get-clipboard" | "gcb" => {
                let b = self.bind("Get-Clipboard", args, &[sw(&["Raw"])], &[]);
                let raw = if b.has("Raw") { " | join \"\\n\"" } else { "" };
                one(format!("clip --get{raw}{}{redirects}", quiet(&b)))
            }
            "new-netfirewallrule" => {
                let b = self.bind(
                    "New-NetFirewallRule",
                    args,
                    &[p(&["DisplayName"]), p(&["Name"]), p(&["Direction"]), p(&["Protocol"]), p(&["LocalPort"]), p(&["RemotePort"]), p(&["Action"]), p(&["Profile"]), p(&["Program"]), p(&["Description"]), p(&["Enabled"])],
                    &[],
                );
                // (netsh, which every Windows has, adds the same rule)
                let mut words = vec!["advfirewall".to_string(), "firewall".into(), "add".into(), "rule".into()];
                let name = b.get("DisplayName").or_else(|| b.get("Name")).cloned();
                let setting = |s: &mut Self, key: &str, expr: Option<Expr>, lower_case: bool| -> Option<String> {
                    let expr = expr?;
                    let value = match &expr {
                        Expr::Array(items) => items.iter().map(|i| literal_text(i).unwrap_or_default()).collect::<Vec<_>>().join(","),
                        other => match literal_text(other) {
                            Some(t) => t,
                            None => return Some(format!("(\"{key}=\" + (str {}))", s.expr(other).wrapped())),
                        },
                    };
                    let value = if lower_case { value.to_lowercase() } else { value };
                    Some(quote(&format!("{key}={value}")))
                };
                words.extend(setting(self, "name", name, false));
                let direction = b.get("Direction").and_then(literal_text).map(|d| if d.eq_ignore_ascii_case("outbound") { "out" } else { "in" }).unwrap_or("in");
                words.push(format!("dir={direction}"));
                words.extend(setting(self, "action", b.get("Action").cloned(), true));
                words.extend(setting(self, "protocol", b.get("Protocol").cloned(), false));
                words.extend(setting(self, "localport", b.get("LocalPort").cloned(), false));
                words.extend(setting(self, "remoteport", b.get("RemotePort").cloned(), false));
                words.extend(setting(self, "profile", b.get("Profile").cloned(), true));
                words.extend(setting(self, "program", b.get("Program").cloned(), false));
                words.extend(setting(self, "description", b.get("Description").cloned(), false));
                // (-Enabled True or False as netsh's enable=yes or no)
                if let Some(enabled) = b.get("Enabled").cloned() {
                    match literal_text(&enabled).map(|e| e.to_lowercase()).or_else(|| self.switch_value(&enabled).map(|b| b.to_string())).as_deref() {
                        Some("true") => words.push("enable=yes".into()),
                        Some("false") => words.push("enable=no".into()),
                        _ => self.problem("New-NetFirewallRule -Enabled other than True or False"),
                    }
                }
                one(format!("netsh {}{}{redirects}", words.join(" "), quiet(&b)))
            }
            "invoke-webrequest" | "iwr" | "invoke-restmethod" | "irm" if matches!(args, [Arg::Value(Expr::Splat(_))]) => {
                // (Its parameters splatted from a map: fetch reads them from the map as it runs)
                let Some(Arg::Value(Expr::Splat(name))) = args.first() else { unreachable!("matched") };
                let how = if matches!(lower, "invoke-restmethod" | "irm") { "--rest" } else { "--full" };
                one(format!("fetch {how} --params ${}{redirects}", self.var_name(name)))
            }
            "invoke-webrequest" | "iwr" | "invoke-restmethod" | "irm" => {
                let rest = matches!(lower, "invoke-restmethod" | "irm");
                let b = self.bind(
                    if rest { "Invoke-RestMethod" } else { "Invoke-WebRequest" },
                    args,
                    &[
                        p(&["Uri"]),
                        p(&["OutFile"]),
                        p(&["Method"]),
                        p(&["Headers"]),
                        p(&["Body"]),
                        p(&["ContentType"]),
                        p(&["UserAgent"]),
                        p(&["TimeoutSec"]),
                        sw(&["UseBasicParsing"]),
                        sw(&["SkipHttpErrorCheck"]),
                        sw(&["PassThru"]),
                        p(&["MaximumRedirection"]),
                    ],
                    &["Uri"],
                );
                let mut text = String::from("fetch");
                if let Some(file) = b.get("OutFile").cloned() {
                    text.push_str(&format!(" -o {}", self.text_word(&file)));
                }
                if let Some(method) = b.get("Method").cloned() {
                    text.push_str(&format!(" -X {}", self.text_word(&method)));
                }
                if let Some(headers) = b.get("Headers").cloned() {
                    text.push_str(&format!(" -H {}", self.text_word(&headers)));
                }
                if let Some(body) = b.get("Body").cloned() {
                    text.push_str(&format!(" -d {}", self.text_word(&body)));
                }
                if let Some(kind) = b.get("ContentType").cloned() {
                    text.push_str(&format!(" --content-type {}", self.text_word(&kind)));
                }
                if let Some(agent) = b.get("UserAgent").cloned() {
                    text.push_str(&format!(" --user-agent {}", self.text_word(&agent)));
                }
                if let Some(seconds) = b.get("TimeoutSec").cloned() {
                    text.push_str(&format!(" --timeout {}", self.text_word(&seconds)));
                }
                // (Both change what the request gives: dropped, an error status failed where PowerShell answered, or
                // redirects were followed where it stopped)
                if b.has("SkipHttpErrorCheck") {
                    text.push_str(" --skip-http-error-check");
                }
                if let Some(most) = b.get("MaximumRedirection").cloned() {
                    text.push_str(&format!(" --max-redirects {}", self.text_word(&most)));
                }
                if b.get("OutFile").is_none() {
                    text.push_str(if rest { " --rest" } else { " --full" });
                }
                let Some(uri) = b.get("Uri").cloned() else {
                    self.problem(format!("{lower} without -Uri"));
                    return Some(None);
                };
                text.push_str(&format!(" {}", self.text_word(&uri)));
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "get-module" | "gmo" => {
                let b = self.bind("Get-Module", args, &[p(&["Name"]), sw(&["ListAvailable"]), sw(&["All"])], &["Name"]);
                let names = b.get("Name").cloned().map(|n| format!(" {}", self.word(&n))).unwrap_or_default();
                let loaded = if b.has("ListAvailable") { "" } else { " --loaded" };
                one(format!("ps-modules{loaded}{names}{}{redirects}", quiet(&b)))
            }
            "select-string" | "sls" => {
                let b = self.bind(
                    "Select-String",
                    args,
                    &[
                        p(&["Pattern"]),
                        p(&["Path"]),
                        p(&["LiteralPath"]),
                        p(&["InputObject"]),
                        sw(&["SimpleMatch"]),
                        sw(&["CaseSensitive"]),
                        sw(&["AllMatches"]),
                        sw(&["NotMatch"]),
                        sw(&["Quiet"]),
                        sw(&["List"]),
                        sw(&["Raw"]),
                        p(&["Context"]),
                        p(&["Include"]),
                        p(&["Exclude"]),
                        sw(&["NoEmphasis"]),
                    ],
                    &["Pattern", "Path"],
                );
                for unsupported in ["Context", "Include", "Exclude"] {
                    if b.has(unsupported) {
                        self.problem(format!("Select-String -{unsupported}"));
                    }
                }
                let mut text = String::from("match-lines");
                for (key, flag) in [("SimpleMatch", " -s"), ("CaseSensitive", " -c"), ("AllMatches", " -a"), ("NotMatch", " -v"), ("Quiet", " -q"), ("List", " --first")] {
                    if b.has(key) {
                        text.push_str(flag);
                    }
                }
                if self.shown == Some(args.as_ptr()) && !b.has("Quiet") && !b.has("Raw") {
                    text.push_str(" --show");
                }
                let Some(pattern) = b.get("Pattern").cloned() else {
                    self.problem("Select-String without a pattern");
                    return Some(None);
                };
                // (A pattern is text, never matched to files; -LiteralPath's wildcards are its name, 2026-12-10)
                text.push_str(&format!(" {}", self.text_word(&pattern)));
                match (b.get("Path").cloned(), b.get("LiteralPath").cloned()) {
                    (Some(path), _) => text.push_str(&format!(" --path {}", self.path_word(&path, true))),
                    (None, Some(path)) => text.push_str(&format!(" --path {}", self.path_word(&path, false))),
                    _ => {}
                }
                if let Some(input) = b.get("InputObject").cloned() {
                    text.push_str(&format!(" {}", self.word(&input)));
                }
                let mut stages = vec![format!("{text}{}", quiet(&b))];
                if b.has("Raw") {
                    stages.push("get line".into());
                }
                stages.last_mut().into_iter().for_each(|last| last.push_str(redirects));
                Some(Some(stages))
            }
            "get-process" | "gps" => {
                let b = self.bind("Get-Process", args, &[p(&["Name", "ProcessName"]), p(&["Id"]), p(&["InputObject"]), sw(&["IncludeUserName"])], &["Name"]);
                // (-InputObject: the process given, read again)
                if let Some(process) = b.get("InputObject").cloned() {
                    return one(format!("echo {}{}{redirects}", self.word(&process), quiet(&b)));
                }
                let mut text = String::from("ps");
                if let Some(name) = b.get("Name").cloned() {
                    text.push_str(&format!(" --name {}", self.text_word(&name)));
                }
                if let Some(id) = b.get("Id").cloned() {
                    text.push_str(&format!(" --id {}", self.word(&id)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "stop-process" | "spps" => {
                let b = self.bind("Stop-Process", args, &[p(&["Id"]), p(&["Name", "ProcessName"]), p(&["InputObject"]), sw(&["Force"]), sw(&["PassThru"])], &["Id"]);
                let q = quiet(&b);
                if let Some(name) = b.get("Name").cloned() {
                    let name = self.text_word(&name);
                    return Some(Some(vec![format!("ps --name {name}{q}"), format!("kill{q}{redirects}")]));
                }
                let ids = b.get("Id").or_else(|| b.get("InputObject")).cloned().map(|i| format!(" {}", self.word(&i))).unwrap_or_default();
                one(format!("kill{ids}{q}{redirects}"))
            }
            "wait-process" => {
                let b = self.bind("Wait-Process", args, &[p(&["Id"]), p(&["Name", "ProcessName"]), p(&["InputObject"]), p(&["Timeout"])], &["Name"]);
                let timeout = b.get("Timeout").cloned().map(|t| format!(" --timeout {}", self.word(&t))).unwrap_or_default();
                let q = quiet(&b);
                if let Some(name) = b.get("Name").cloned() {
                    let name = self.text_word(&name);
                    return Some(Some(vec![format!("ps --name {name}{q}"), format!("wait-pid{timeout}{q}{redirects}")]));
                }
                let ids = b.get("Id").or_else(|| b.get("InputObject")).cloned().map(|i| format!(" {}", self.word(&i))).unwrap_or_default();
                one(format!("wait-pid{timeout}{ids}{q}{redirects}"))
            }
            "get-nettcpconnection" => {
                let b = self.bind(
                    "Get-NetTCPConnection",
                    args,
                    &[p(&["LocalAddress"]), p(&["LocalPort"]), p(&["RemoteAddress"]), p(&["RemotePort"]), p(&["State"]), p(&["OwningProcess"])],
                    &["LocalAddress", "LocalPort"],
                );
                if let Some(state) = b.get("State").and_then(literal_text)
                    && !state.eq_ignore_ascii_case("Listen")
                {
                    self.problem(format!("Get-NetTCPConnection -State {state}"));
                }
                if b.get("State").is_none() || b.has("RemoteAddress") || b.has("RemotePort") {
                    self.problem("Get-NetTCPConnection for connections other than those listening (-State Listen)");
                }
                let mut stages = Vec::new();
                let port = b.get("LocalPort").cloned().map(|p| format!(" --port {}", self.word(&p))).unwrap_or_default();
                stages.push(format!("ports{port}"));
                if let Some(owner) = b.get("OwningProcess").cloned() {
                    stages.push(format!("where {{ $it.OwningProcess == {} }}", self.expr(&owner).wrapped()));
                }
                if let Some(address) = b.get("LocalAddress").cloned() {
                    stages.push(format!("where {{ $it.LocalAddress == {} }}", self.expr(&address).wrapped()));
                }
                // (No connection found is an error, as PowerShell's is)
                let ending = format!("{}{redirects}", quiet(&b));
                stages.last_mut().into_iter().for_each(|last| last.push_str(&ending));
                Some(Some(stages))
            }
            "start-process" | "saps" | "start" => {
                let b = self.bind(
                    "Start-Process",
                    args,
                    &[
                        p(&["FilePath"]),
                        p(&["ArgumentList", "Args"]),
                        p(&["WorkingDirectory"]),
                        sw(&["Wait"]),
                        sw(&["NoNewWindow"]),
                        sw(&["PassThru"]),
                        p(&["WindowStyle"]),
                        p(&["Verb"]),
                        p(&["RedirectStandardOutput"]),
                        p(&["RedirectStandardError"]),
                        p(&["RedirectStandardInput"]),
                        sw(&["UseNewEnvironment"]),
                        sw(&["LoadUserProfile"]),
                    ],
                    &["FilePath", "ArgumentList"],
                );
                let Some(file) = b.get("FilePath").cloned() else {
                    self.problem("Start-Process without a program");
                    return Some(None);
                };
                let mut text = String::from("start");
                if b.has("Wait") {
                    text.push_str(" --wait");
                }
                if b.has("PassThru") {
                    text.push_str(" --passthru");
                }
                let hidden = b.get("WindowStyle").and_then(literal_text).is_some_and(|w| w.eq_ignore_ascii_case("hidden"));
                if !b.has("NoNewWindow") && !hidden {
                    text.push_str(" --window");
                }
                if let Some(verb) = b.get("Verb").and_then(literal_text) {
                    text.push_str(&format!(" --verb {}", quote(&verb)));
                }
                // (-WorkingDirectory is a wildcard path, so a folder named with [ ] is given escaped, as
                // [WildcardPattern]::Escape makes it)
                if let Some(value) = b.get("WorkingDirectory").cloned() {
                    text.push_str(&format!(" --dir ({})", unescaped_wildcard(&self.expr(&value).wrapped())));
                }
                for (key, flag) in [("RedirectStandardOutput", "--out"), ("RedirectStandardError", "--err"), ("RedirectStandardInput", "--in")] {
                    if let Some(value) = b.get(key).cloned() {
                        text.push_str(&format!(" {flag} {}", self.word(&value)));
                    }
                }
                // (The arguments are joined with spaces and read again as a command line, as Start-Process does)
                if let Some(list) = b.get("ArgumentList").cloned() {
                    text.push_str(&format!(" --arg-line {}", self.word(&list)));
                }
                text.push_str(&format!(" {}", self.word(&file)));
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "start-transcript" => {
                let b = self.bind(
                    "Start-Transcript",
                    args,
                    &[p(&["Path"]), p(&["LiteralPath"]), p(&["OutputDirectory"]), sw(&["Append"]), sw(&["UseMinimalHeader"]), sw(&["IncludeInvocationHeader"]), sw(&["Force"]), sw(&["NoClobber"])],
                    &["Path"],
                );
                let append = if b.has("Append") { " -a" } else { "" };
                let path = match (b.get("Path").or_else(|| b.get("LiteralPath")).cloned(), b.get("OutputDirectory").cloned()) {
                    (Some(path), _) => self.word(&path),
                    (None, dir) => {
                        let dir = dir.map(|d| self.word(&d)).unwrap_or_else(|| "(special-folder MyDocuments)".into());
                        format!("(join-path {dir} (\"PowerShell_transcript.\" + (host-name) + \".\" + (date --format yyyyMMddHHmmss) + \".txt\"))")
                    }
                };
                one(format!("transcript start{append} {path}{}{redirects}", quiet(&b)))
            }
            "stop-transcript" => {
                let b = self.bind("Stop-Transcript", args, &[], &[]);
                one(format!("transcript stop{}{redirects}", quiet(&b)))
            }
            "read-host" => {
                let b = self.bind("Read-Host", args, &[p(&["Prompt"]), sw(&["AsSecureString"]), sw(&["MaskInput"])], &["Prompt"]);
                let secret = if b.has("AsSecureString") || b.has("MaskInput") { " --secret" } else { "" };
                let prompt = b.get("Prompt").cloned().map(|p| format!(" {}", self.word(&p))).unwrap_or_default();
                one(format!("read-line{secret}{prompt}{redirects}"))
            }
            "get-random" => {
                let b = self.bind("Get-Random", args, &[p(&["Maximum"]), p(&["Minimum"]), p(&["InputObject"]), p(&["Count"]), p(&["SetSeed"]), sw(&["Shuffle"])], &["Maximum"]);
                let mut text = String::from("random");
                for (key, flag) in [("Minimum", "--min"), ("Maximum", "--max"), ("Count", "--count")] {
                    if let Some(value) = b.get(key).cloned() {
                        text.push_str(&format!(" {flag} {}", self.word(&value)));
                    }
                }
                if b.has("Shuffle") {
                    text.push_str(" --count 2147483647");
                }
                // (A list given is its items to pick from, as it is piped)
                if let Some(input) = b.get("InputObject").cloned() {
                    text.push_str(&format!(" {}", self.word(&input)));
                }
                one(format!("{text}{redirects}"))
            }
            "new-object" => {
                let b = self.bind("New-Object", args, &[p(&["TypeName"]), p(&["ArgumentList"]), p(&["Property"]), p(&["ComObject"]), sw(&["Strict"])], &["TypeName", "ArgumentList"]);
                if let Some(com) = b.get("ComObject").cloned() {
                    // (WScript.Shell makes Windows' shortcuts, which `shortcut` saves)
                    if !literal_text(&com).is_some_and(|c| c.eq_ignore_ascii_case("WScript.Shell")) {
                        self.problem("New-Object -ComObject other than WScript.Shell");
                        return Some(None);
                    }
                    return one(format!("echo ({{ComObject: \"WScript.Shell\"}}){redirects}"));
                }
                let ty = b.get("TypeName").and_then(literal_text).unwrap_or_default();
                let short = short_type(&ty);
                let text = match short.as_str() {
                    "psobject" | "pscustomobject" | "object" | "hashtable" => match b.get("Property").cloned() {
                        Some(map) if short != "hashtable" => format!("object {}", self.word(&map)),
                        Some(map) => format!("echo {}", self.word(&map)),
                        None => "from-json \"{}\"".into(),
                    },
                    "utf8encoding" | "asciiencoding" | "unicodeencoding" => format!("echo {}", quote(short.trim_end_matches("encoding"))),
                    _ => match kind_of_type(&ty, &[]) {
                        Some(Kind::List { .. } | Kind::Queue | Kind::Stack | Kind::Set { .. }) => format!("list{}", collection_of(&ty)),
                        Some(Kind::Builder) => "echo \"\"".into(),
                        Some(Kind::Dict { .. }) => "from-json \"{}\"".into(),
                        Some(Kind::Hasher(_)) => "echo ({Key: []})".into(),
                        // (A regex is kept as its pattern)
                        Some(Kind::Regex { .. }) => match b.get("ArgumentList").cloned() {
                            Some(pattern) => format!("echo (str {})", self.expr(&pattern).wrapped()),
                            None => {
                                self.problem("New-Object regex without a pattern");
                                return Some(None);
                            }
                        },
                        _ if ty.is_empty() => {
                            self.problem("New-Object of a type not written as it is");
                            return Some(None);
                        }
                        _ => {
                            self.problem(format!("New-Object {ty}"));
                            return Some(None);
                        }
                    },
                };
                one(format!("{text}{redirects}"))
            }
            "import-module" | "ipmo" => {
                let b = self.bind("Import-Module", args, &[p(&["Name"]), p(&["MinimumVersion"]), p(&["RequiredVersion"]), sw(&["Force"]), sw(&["Global"]), p(&["Prefix"]), sw(&["PassThru"]), sw(&["DisableNameChecking"])], &["Name"]);
                let Some(name) = b.get("Name").cloned() else {
                    self.problem("Import-Module without a module");
                    return Some(None);
                };
                // (A module the project has, by its path, is its functions, read in as a script is)
                // (A path made as the script runs, as "$PSScriptRoot/x.psm1" is, is the project's too)
                let text = literal_text(&name).unwrap_or_default();
                let local = literal_text(&name).is_none_or(|t| t.contains(['/', '\\']) || t.ends_with(".psm1") || t.ends_with(".ps1"));
                if !local {
                    self.problem(format!("Import-Module {text}, a module of PowerShell's own"));
                    return Some(None);
                }
                let path = self.word(&name);
                one(format!("source {path}{}{redirects}", quiet(&b)))
            }
            "new-timespan" => {
                let b = self.bind("New-TimeSpan", args, &[p(&["Start"]), p(&["End"]), p(&["Days"]), p(&["Hours"]), p(&["Minutes"]), p(&["Seconds"]), p(&["Milliseconds"])], &["Start", "End"]);
                if b.has("Start") || b.has("End") {
                    // (Each a date, or text read as one)
                    let start = b.get("Start").cloned().map(|e| format!("(date --parse {})", self.word(&e))).unwrap_or_else(|| "(date)".into());
                    let end = b.get("End").cloned().map(|e| format!("(date --parse {})", self.word(&e))).unwrap_or_else(|| "(date)".into());
                    return one(format!("echo ({end} - {start}){redirects}"));
                }
                let mut text = String::from("span");
                for (key, flag) in [("Days", "--days"), ("Hours", "--hours"), ("Minutes", "--minutes"), ("Seconds", "--seconds"), ("Milliseconds", "--ms")] {
                    if let Some(value) = b.get(key).cloned() {
                        text.push_str(&format!(" {flag} {}", self.word(&value)));
                    }
                }
                one(format!("{text}{redirects}"))
            }
            "get-filehash" => {
                let b = self.bind("Get-FileHash", args, &[p(&["Path"]), p(&["LiteralPath"]), p(&["Algorithm"]), p(&["InputStream"])], &["Path"]);
                if b.has("InputStream") {
                    self.problem("Get-FileHash -InputStream");
                }
                let algorithm = b.get("Algorithm").cloned().map(|a| format!(" -a {}", self.word(&a))).unwrap_or_default();
                let path = match (b.get("Path").cloned(), b.get("LiteralPath").cloned()) {
                    (Some(p), _) => format!(" {}", self.path_word(&p, true)),
                    (None, Some(p)) => format!(" {}", self.path_word(&p, false)),
                    _ => String::new(),
                };
                one(format!("hash --file{algorithm}{path}{}{redirects}", quiet(&b)))
            }
            "export-modulemember" => Some(None),
            "group-object" | "group" => {
                let b = self.bind("Group-Object", args, &[p(&["Property"]), sw(&["NoElement"]), sw(&["CaseSensitive"]), sw(&["AsHashTable"]), sw(&["AsString"])], &["Property"]);
                let mut text = String::from("group");
                if let Some(by) = b.get("Property").cloned() {
                    let was = std::mem::replace(&mut self.it, true);
                    let by = match literal_text(&by) {
                        Some(name) => quote(&name),
                        None => self.word(&by),
                    };
                    self.it = was;
                    text.push_str(&format!(" --by {by}"));
                }
                if b.has("NoElement") {
                    text.push_str(" --no-element");
                }
                if b.has("CaseSensitive") {
                    text.push_str(" --case-sensitive");
                }
                let mut stages = vec![text];
                // (-AsHashTable: each group's members by its name)
                if b.has("AsHashTable") {
                    stages.push("each { map-of $it.Name $it.Group } | each --begin { let ps_groups = {} } --end { $ps_groups } { let ps_groups = $ps_groups + $it }".into());
                }
                stages.last_mut().into_iter().for_each(|last| last.push_str(redirects));
                Some(Some(stages))
            }
            "get-member" | "gm" => {
                let b = self.bind("Get-Member", args, &[p(&["Name"]), p(&["MemberType", "Type"]), sw(&["Force"]), sw(&["Static"])], &["Name"]);
                if let Some(kind) = b.get("MemberType").and_then(literal_text)
                    && !kind.to_lowercase().contains("property")
                {
                    self.problem(format!("Get-Member -MemberType {kind}"));
                }
                let mut stages = vec!["members".to_string()];
                if let Some(name) = b.get("Name").cloned() {
                    stages.push(format!("where {{ ($it.Name | like {}) }}", self.text_word(&name)));
                }
                stages.last_mut().into_iter().for_each(|last| last.push_str(redirects));
                Some(Some(stages))
            }
            "import-csv" | "ipcsv" | "convertfrom-csv" => {
                let b = self.bind("Import-Csv", args, &[p(&["Path", "LiteralPath"]), p(&["InputObject"]), p(&["Delimiter"]), p(&["Header"]), p(&["Encoding"]), sw(&["UseCulture"])], &["Path"]);
                let mut text = String::from("from-csv");
                if let Some(d) = b.get("Delimiter").cloned() {
                    text.push_str(&format!(" -d {}", self.word(&d)));
                }
                if let Some(h) = b.get("Header").cloned() {
                    text.push_str(&format!(" --header {}", self.word(&h)));
                }
                if lower == "convertfrom-csv" {
                    if let Some(input) = b.get("Path").or_else(|| b.get("InputObject")).cloned() {
                        text.push_str(&format!(" {}", self.word(&input)));
                    }
                } else if let Some(path) = b.get("Path").cloned() {
                    text.push_str(&format!(" --path {}", self.word(&path)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "export-csv" | "epcsv" | "convertto-csv" => {
                let b = self.bind(
                    "Export-Csv",
                    args,
                    &[p(&["Path", "LiteralPath"]), p(&["InputObject"]), p(&["Delimiter"]), sw(&["NoTypeInformation", "NTI"]), sw(&["Append"]), sw(&["Force"]), p(&["Encoding"]), sw(&["NoHeader"]), sw(&["UseCulture"]), p(&["UseQuotes"])],
                    &["Path"],
                );
                let mut text = String::new();
                if let Some(input) = b.get("InputObject").cloned() {
                    text.push_str(&format!("echo {} | ", self.word(&input)));
                }
                text.push_str("to-csv");
                if let Some(d) = b.get("Delimiter").cloned() {
                    text.push_str(&format!(" -d {}", self.word(&d)));
                }
                if b.has("NoHeader") {
                    text.push_str(" --no-header");
                }
                if b.has("Append") {
                    text.push_str(" -a");
                }
                if lower != "convertto-csv"
                    && let Some(path) = b.get("Path").cloned()
                {
                    text.push_str(&format!(" --path {}", self.word(&path)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "remove-variable" | "rv" => {
                let b = self.bind("Remove-Variable", args, &[p(&["Name"]), p(&["Scope"]), sw(&["Force"])], &["Name"]);
                let names: Vec<String> = match b.get("Name") {
                    Some(Expr::Array(items)) => items.iter().filter_map(literal_text).collect(),
                    Some(other) => literal_text(other).into_iter().collect(),
                    None => Vec::new(),
                };
                if names.is_empty() {
                    self.problem("Remove-Variable of a name from a value");
                    return Some(None);
                }
                let lets: Vec<String> = names.iter().map(|n| format!("let {} = null", self.var_name(n))).collect();
                one(lets.join("; "))
            }
            "invoke-command" | "icm" => {
                let b = self.bind("Invoke-Command", args, &[p(&["ScriptBlock"]), p(&["ArgumentList", "Args"]), sw(&["NoNewScope"])], &["ScriptBlock"]);
                let Some(block) = b.get("ScriptBlock").cloned() else {
                    self.problem("Invoke-Command without a script block (on other computers)");
                    return Some(None);
                };
                let block = self.word(&block);
                // (Each of a list's items is an argument of its own, as Invoke-Command gives them)
                let rest = match b.get("ArgumentList").cloned() {
                    Some(Expr::Array(items)) => items.iter().map(|i| format!(" {}", self.value_word(i))).collect(),
                    Some(one) => format!(" {}", self.value_word(&one)),
                    None => String::new(),
                };
                one(format!("run {block}{rest}{redirects}"))
            }
            "get-itempropertyvalue" | "gpv" | "get-itemproperty" | "gp" | "set-itemproperty" | "sp" | "remove-itemproperty" | "rp" | "new-itemproperty" => {
                let b = self.bind("ItemProperty", args, &[p(&["Path", "LiteralPath"]), p(&["Name"]), p(&["Value"]), p(&["PropertyType", "Type"]), sw(&["Force"])], &["Path", "Name", "Value"]);
                let Some(path) = b.get("Path").cloned() else {
                    self.problem(format!("{lower} without a path"));
                    return Some(None);
                };
                let path = self.word(&path);
                let name = b.get("Name").cloned().map(|n| format!(" {}", self.word(&n))).unwrap_or_default();
                let text = match lower {
                    "get-itempropertyvalue" | "gpv" => format!("registry get{} {path}{name}", ""),
                    "get-itemproperty" | "gp" => format!("registry get --all {path}{name}"),
                    "remove-itemproperty" | "rp" => format!("registry remove {path}{name}"),
                    _ => {
                        let value = b.get("Value").cloned().map(|v| format!(" {}", self.word(&v))).unwrap_or_default();
                        let ty = b.get("PropertyType").cloned().map(|t| format!(" --type {}", self.word(&t))).unwrap_or_default();
                        format!("registry set{ty} {path}{name}{value}")
                    }
                };
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "get-winevent" => {
                let b = self.bind("Get-WinEvent", args, &[p(&["LogName"]), p(&["FilterHashtable"]), p(&["MaxEvents"]), sw(&["Oldest"])], &["LogName"]);
                let mut text = String::from("win-events");
                if let Some(n) = b.get("MaxEvents").cloned() {
                    text.push_str(&format!(" --max {}", self.word(&n)));
                }
                if let Some(log) = b.get("LogName").cloned() {
                    text.push_str(&format!(" --log {}", self.word(&log)));
                }
                if let Some(filter) = b.get("FilterHashtable").cloned() {
                    text.push_str(&format!(" --filter {}", self.word(&filter)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "get-ciminstance" | "gcim" | "get-wmiobject" | "gwmi" => {
                let b = self.bind("Get-CimInstance", args, &[p(&["ClassName", "Class"]), p(&["Filter"]), p(&["Namespace"]), p(&["Property"])], &["ClassName"]);
                let class = b.get("ClassName").and_then(literal_text).unwrap_or_default();
                if !class.eq_ignore_ascii_case("Win32_Process") {
                    self.problem(format!("Get-CimInstance {class}"));
                    return Some(None);
                }
                // (Win32_Process is the processes; a filter by Name is the program's name)
                let mut text = String::from("ps");
                if let Some(filter) = b.get("Filter").cloned() {
                    let filter_text = literal_text(&filter).unwrap_or_default();
                    let name = filter_text
                        .split_once('=')
                        .filter(|(k, _)| k.trim().eq_ignore_ascii_case("Name"))
                        .map(|(_, v)| v.trim().trim_matches(['\'', '"']).trim_end_matches(".exe").to_string());
                    match name {
                        Some(name) => text.push_str(&format!(" --name {} 2> /dev/null", quote(&name))),
                        None => {
                            self.problem(format!("Get-CimInstance -Filter {filter_text}"));
                            return Some(None);
                        }
                    }
                }
                one(format!("{text}{redirects}"))
            }
            "set-item" | "si" => {
                let b = self.bind("Set-Item", args, &[p(&["Path", "LiteralPath"]), p(&["Value"]), sw(&["Force"])], &["Path", "Value"]);
                let path = b.get("Path").cloned();
                let name = match &path {
                    Some(Expr::Str { parts, .. } | Expr::Bare(parts)) => match parts.first() {
                        Some(StrPart::Text(t)) if t.to_lowercase().starts_with("env:") => {
                            let mut rest = parts.clone();
                            rest[0] = StrPart::Text(t[4..].to_string());
                            Some(Expr::Str { parts: rest, expandable: true })
                        }
                        _ => None,
                    },
                    _ => None,
                };
                let Some(name) = name else {
                    self.problem("Set-Item on something other than an environment variable");
                    return Some(None);
                };
                let value = b.get("Value").cloned().map(|v| self.word(&v)).unwrap_or_else(|| "\"\"".into());
                let name = self.word(&name);
                one(format!("env-var --set {name} {value}{redirects}"))
            }
            "get-culture" => one(format!("echo {{Name: \"en-US\", TextInfo: {{ToString: \"TextInfo - en-US\"}}}}{redirects}")),
            // (The PowerShell Gallery's modules are PowerShell's own: installed for PowerShell, by PowerShell)
            "install-module" | "update-module" | "uninstall-module" | "install-psresource" | "update-psresource" | "uninstall-psresource" => {
                let mut words = Vec::new();
                for arg in args {
                    match arg {
                        Arg::Param(name, None) => words.push(format!("-{name}")),
                        Arg::Param(name, Some(value)) => match self.switch_value(value) {
                            Some(b) => words.push(format!("-{name}:\\${b}")),
                            None => words.push(format!("-{name}:{}", self.ps_value(value))),
                        },
                        Arg::Value(value) => words.push(self.ps_value(value)),
                    }
                }
                let cmdlet = match lower {
                    "install-module" => "Install-Module",
                    "update-module" => "Update-Module",
                    "uninstall-module" => "Uninstall-Module",
                    "install-psresource" => "Install-PSResource",
                    "update-psresource" => "Update-PSResource",
                    _ => "Uninstall-PSResource",
                };
                let command = format!("{cmdlet} {}", words.join(" "));
                one(format!("pwsh -NoProfile -Command \"{}\"{redirects}", command.trim()))
            }
            _ => self.portable_cmdlet(lower, args, redirects),
        }
    }

    /// A static member by its type and name in small letters; `written` is the name as written, an enum value's.
    pub(super) fn more_static_member(&mut self, ty: &str, name: &str, written: &str) -> Option<Ex> {
        let short = short_type(ty);
        Some(match (short.as_str(), name) {
            ("runtimeinformation", "osarchitecture" | "processarchitecture") => Ex::atom("$arch"),
            ("encoding", "utf8" | "default" | "ascii" | "unicode") => Ex::atom(quote(name)),
            ("datetimeoffset", "utcnow") => Ex::atom("(date -u)"),
            ("datetimeoffset", "now") => Ex::atom("(date)"),
            ("bitconverter", "islittleendian") => Ex::atom("true"),
            ("unixfilemode", _) => {
                let bits = match name {
                    "userread" => 0o400,
                    "userwrite" => 0o200,
                    "userexecute" => 0o100,
                    "groupread" => 0o40,
                    "groupwrite" => 0o20,
                    "groupexecute" => 0o10,
                    "otherread" => 0o4,
                    "otherwrite" => 0o2,
                    "otherexecute" => 0o1,
                    "setuser" => 0o4000,
                    "setgroup" => 0o2000,
                    "stickybit" => 0o1000,
                    _ => 0,
                };
                Ex::atom(bits.to_string())
            }
            ("cultureinfo", _) => Ex::atom("\"\""),
            ("runtimeinformation", "osdescription") => Ex::atom("$os"),
            ("environment", "processorcount") => Ex::atom("(cpu-count)"),
            ("environment", "machinename") => Ex::atom("(host-name)"),
            ("environment", "username") => Ex::atom("(if $os == \"windows\" { $env.USERNAME } else { $env.USER })"),
            ("environment", "currentdirectory") => Ex::atom("(pwd)"),
            ("environment", "is64bitoperatingsystem" | "is64bitprocess") => Ex::atom("true"),
            ("timespan", "zero") => Ex::atom("(span)"),
            ("datetime", "minvalue") => Ex::atom("(date --parse \"0001-01-01\")"),
            ("datetime", "maxvalue") => Ex::atom("(date --parse \"9999-12-31T23:59:59\")"),
            ("datetime", "today") => Ex::atom("(date).date"),
            ("ipaddress", "loopback") => Ex::atom("\"127.0.0.1\""),
            ("ipaddress", "any") => Ex::atom("\"0.0.0.0\""),
            ("ipaddress", "ipv6loopback") => Ex::atom("\"::1\""),
            ("stringcomparison" | "stringcomparer" | "stringsplitoptions" | "environmentvariabletarget" | "regexoptions", _) => Ex::atom(quote(written)),
            ("int64" | "long", "maxvalue") => Ex::atom("9223372036854775807"),
            ("int" | "int32", "minvalue") => Ex::atom("-2147483648"),
            ("double", "maxvalue") => Ex::atom("1.7976931348623157e308"),
            ("math", "pi") => Ex::atom("3.141592653589793"),
            ("math", "e") => Ex::atom("2.718281828459045"),
            ("io.path" | "path", "directoryseparatorchar") => Ex::atom("(if $os == \"windows\" { \"\\\\\" } else { \"/\" })"),
            _ => return None,
        })
    }

    pub(super) fn more_static_method(&mut self, ty: &str, method: &str, args: &[Expr]) -> Option<Ex> {
        let short = short_type(ty);
        let words: Vec<String> = args.iter().map(|a| self.word(a)).collect();
        let w = |i: usize| words.get(i).cloned().unwrap_or_default();
        Some(match (short.as_str(), method, args.len()) {
            ("regex", "match" | "matches", 2 | 3) => {
                let all = if method == "matches" { " -a" } else { "" };
                let i = if ignores_case(args.get(2)) { " -i" } else { "" };
                // (A pattern .NET can't read fails as its Match throws)
                let name = if method == "matches" { "Matches" } else { "Match" };
                Ex::atom(format!("(dotnet-call Regex.{name} {} regex-match{all}{i} {} {})", args.len(), w(1), w(0)))
            }
            ("regex", "ismatch", 3) => {
                let text = self.expr(&args[0]).wrapped();
                let pattern = if ignores_case(args.get(2)) { format!("(\"(?i)\" + {})", self.expr(&args[1]).wrapped()) } else { w(1) };
                Ex::op(format!("{text} =~ {pattern}"))
            }
            ("regex", "split", 2) => Ex::atom(format!("({} | dotnet-call Regex.Split 2 split -r {} | list)", self.expr(&args[0]).wrapped(), w(1))),
            ("networkinterface", "getallnetworkinterfaces", 0) => Ex::atom("(net-interfaces | list)"),
            // (A wildcard's special characters, ` * ? [ ], each escaped with a backtick, and back; a backtick before
            // anything else stays, as PowerShell's Unescape leaves it)
            ("wildcardpattern", "escape", 1) => Ex::atom(format!("((str {}) | replace -r {WILDCARD_SPECIAL} '`$1')", self.expr(&args[0]).wrapped())),
            ("wildcardpattern", "unescape", 1) => Ex::atom(format!("({})", unescaped_wildcard(&self.expr(&args[0]).wrapped()))),
            ("wildcardpattern", "containswildcardcharacters", 1) => Ex::op(format!("(str {}) =~ '(?:^|[^`])(?:``)*[*?\\[\\]]'", self.expr(&args[0]).wrapped())),
            ("regex", "unescape", 1) => Ex::atom(format!("({} | replace -r '\\\\(.)' '$1')", self.expr(&args[0]).wrapped())),
            // (A pattern .NET can't read fails as its constructor throws)
            ("regex", "new", n @ (1 | 2)) => {
                let pattern = if ignores_case(args.get(1)) { format!("(\"(?i)\" + {})", self.expr(&args[0]).wrapped()) } else { self.expr(&args[0]).wrapped() };
                Ex::atom(format!("(dotnet-call Regex..ctor {n} str {pattern})"))
            }
            ("guid", "newguid", 0) => Ex::atom("(guid)"),
            ("tcplistener", "new", 2) => Ex::atom(format!("{{Address: {}, Port: {}, LocalEndpoint: null}}", self.expr(&args[0]).text, self.expr(&args[1]).text)),
            ("file", "openread", 1) => Ex::atom(format!("{{Stream: (dotnet-call File.OpenRead 1 full-path {})}}", w(0))),
            ("processstartinfo", "new", 0..=2) => {
                let file = args.first().map(|a| self.expr(a).text).unwrap_or_else(|| "\"\"".into());
                let line = args.get(1).map(|a| self.expr(a).text).unwrap_or_else(|| "\"\"".into());
                Ex::atom(format!("{{FileName: {file}, Arguments: {line}, ArgumentList: [], WorkingDirectory: \"\", UseShellExecute: false, RedirectStandardOutput: false, RedirectStandardError: false, CreateNoWindow: false, Environment: ({{}} + $env)}}"))
            }
            // ([scriptblock]::Create("$Command 2>&1"): the block given, run with those redirections. Its text would be
            // Proxy Terminal's, not PowerShell's, so it's run, not read again)
            ("scriptblock", "create", 1) if let Some((var, redirects)) = block_with_redirects(&args[0]) => {
                let var = self.var_name(&var);
                Ex::atom(format!("{{ run ${var}{redirects} }}"))
            }
            ("scriptblock", "create", 1) => Ex::atom(format!("(dotnet-call ScriptBlock.Create 1 ps-block {})", w(0))),
            ("utf8encoding" | "asciiencoding" | "unicodeencoding" | "utf32encoding", "new", _) => Ex::atom(quote(short.trim_end_matches("encoding"))),
            ("hmacsha256" | "hmacsha512" | "hmacsha384" | "hmacsha1" | "hmacmd5", "new", 0 | 1) => Ex::atom(format!("{{Key: {}}}", if args.is_empty() { "[]".into() } else { self.expr(&args[0]).text })),
            ("windowsidentity", "getcurrent", 0) => Ex::atom("{Name: (if $os == \"windows\" { $env.USERNAME } else { $env.USER })}"),
            ("guid", "parse", 1) => Ex::atom(format!("(dotnet-call Guid.Parse 1 str {})", w(0))),
            ("path", "gettempfilename", 0) => Ex::atom("(tempfile)"),
            ("path", "getrandomfilename", 0) => Ex::atom("((guid --format N | substr 0 8) + \".\" + (guid --format N | substr 0 3))"),
            ("path", "getrelativepath", 2) => Ex::atom(format!("(relative-path {} {})", w(0), w(1))),
            ("path", "getfullpath", 1) => Ex::atom(format!("(dotnet-call Path.GetFullPath 1 full-path {})", w(0))),
            // (A whole path stays itself, as GetFullPath(path, basePath) keeps it)
            ("path", "getfullpath", 2) => Ex::atom(format!("(full-path --from {} {})", w(1), w(0))),
            ("path", "ispathrooted", 1) => Ex::atom(format!("(full-path --is-rooted {})", w(0))),
            ("path", "ispathfullyqualified", 1) => Ex::atom(format!("(full-path --is-qualified {})", w(0))),
            ("path", "changeextension", 2) => {
                let path = w(0);
                let ext = self.expr(&args[1]).wrapped();
                Ex::op(format!("(join-path (dirname {path}) (basename --stem {path})) + (if null == {ext} {{ \"\" }} else if ({ext} | starts-with \".\") {{ {ext} }} else {{ \".\" + {ext} }})"))
            }
            ("path", "hasextension", 1) => Ex::op(format!("(basename --ext {}) != \"\"", w(0))),
            ("path", "getpathroot", 1) => Ex::atom(format!("(full-path --root {})", w(0))),
            ("path", "getinvalidfilenamechars" | "getinvalidpathchars", 0) => Ex::atom("[\"<\", \">\", \":\", '\"', \"/\", \"\\\\\", \"|\", \"?\", \"*\"]"),
            ("file", "readlines", n @ (1 | 2)) => Ex::atom(format!("(dotnet-call File.ReadLines {n} cat --lines {})", w(0))),
            ("file", "readallbytes", 1) => Ex::atom(format!("(dotnet-call File.ReadAllBytes 1 cat --bytes {})", w(0))),
            ("file", "writeallbytes", 2) => Ex::atom(format!("(dotnet-call File.WriteAllBytes 2 save --bytes {} {})", w(0), w(1))),
            ("file", "appendalllines", n @ (2 | 3)) => Ex::atom(format!("(dotnet-call File.AppendAllLines {n} save -a {} {})", w(0), w(1))),
            ("file", "delete", 1) => Ex::atom(format!("(dotnet-call File.Delete 1 rm -f {})", w(0))),
            // (File.Copy and File.Move keep a file already there, failing, unless told to overwrite it)
            ("file", "copy" | "move", 2 | 3) => {
                let command = if method == "copy" { "dotnet-call File.Copy {n} cp" } else { "dotnet-call File.Move {n} mv" };
                let command = command.replace("{n}", &args.len().to_string());
                let (from, to) = (w(0), w(1));
                if args.len() == 2 {
                    Ex::atom(format!("({command} -n {from} {to})"))
                } else {
                    let overwrite = self.expr(&args[2]).wrapped();
                    Ex::atom(format!("(if {overwrite} {{ {command} -f {from} {to} }} else {{ {command} -n {from} {to} }})"))
                }
            }
            ("file", "getlastwritetime", 1) => Ex::atom(format!("(stat {}).modified", w(0))),
            ("directory", "getfiles", 1) => Ex::atom(format!("(dotnet-call Directory.GetFiles 1 ls --files {} | get path)", w(0))),
            ("directory", "getfiles", 2) => Ex::atom(format!("(dotnet-call Directory.GetFiles 2 ls --files {} --filter {} | get path)", w(0), w(1))),
            ("directory", "getdirectories", 1) => Ex::atom(format!("(dotnet-call Directory.GetDirectories 1 ls --dirs {} | get path)", w(0))),
            ("directory", "delete", 1) => Ex::atom(format!("(dotnet-call Directory.Delete 1 rm {})", w(0))),
            // (Its contents too only when the second argument says so, 2026-12-10: $false deleted them as well)
            ("directory", "delete", 2) => match self.switch_value(&args[1]) {
                Some(true) => Ex::atom(format!("(dotnet-call Directory.Delete 2 rm -r {})", w(0))),
                Some(false) => Ex::atom(format!("(dotnet-call Directory.Delete 2 rm {})", w(0))),
                None => Ex::atom(format!("(if (bool {}) {{ dotnet-call Directory.Delete 2 rm -r {} }} else {{ dotnet-call Directory.Delete 2 rm {} }})", self.expr(&args[1]).wrapped(), w(0), w(0))),
            },
            ("directory", "getcurrentdirectory", 0) => Ex::atom("(pwd)"),
            ("directory", "setcurrentdirectory", 1) => Ex::atom(format!("(dotnet-call Directory.SetCurrentDirectory 1 cd {})", w(0))),
            // (A folder's value, as .NET's DirectoryInfo, whose FullName is its path, 2026-12-10: its .FullName was null)
            ("directory", "createtempsubdirectory", 0 | 1) => Ex::atom(format!("(stat (tempdir --new{}))", if args.is_empty() { String::new() } else { format!(" {}", w(0)) })),
            ("environment", "getfolderpath", 1) => {
                let folder = match &args[0] {
                    Expr::Static(_, name) => quote(name),
                    other => self.word(other),
                };
                Ex::atom(format!("(dotnet-call Environment.GetFolderPath 1 special-folder {folder})"))
            }
            ("environment", "getenvironmentvariable", 2) => Ex::atom(format!("(env-var --target {} {})", w(1), w(0))),
            ("environment", "setenvironmentvariable", 2 | 3) => {
                let target = if args.len() == 3 { format!(" --target {}", w(2)) } else { String::new() };
                Ex::atom(format!("(env-var --set{target} {} {})", w(0), w(1)))
            }
            ("environment", "getcommandlineargs", 0) => Ex::atom("$args"),
            ("convert", "tobase64string", 1) => Ex::atom(format!("(base64 {})", w(0))),
            ("convert", "frombase64string", 1) => Ex::atom(format!("(dotnet-call Convert.FromBase64String 1 base64 -d --bytes {})", w(0))),
            ("convert", "tohexstring", 1) => Ex::atom(format!("({} | each {{ format \"{{0:X2}}\" $it }} | join \"\")", self.expr(&args[0]).wrapped())),
            // (A number out of the type's range is refused, as .NET's OverflowException)
            // (Text that isn't a whole number, or one too large, fails as .NET's Convert throws)
            ("convert", "toint32" | "toint64" | "toint16", 1) => {
                let cast = super::whole_cast(super::whole_type(method.trim_start_matches("to")).flatten(), &w(0));
                let name = match method { "toint16" => "ToInt16", "toint32" => "ToInt32", _ => "ToInt64" };
                Ex::atom(format!("(dotnet-call Convert.{name} 1 {}", cast.trim_start_matches('(')))
            }
            // (From base 16 as 0x text, the top bit of 8 digits making it negative as in .NET; base 10 as it is;
            // others aren't translated)
            ("convert", "toint32", 2) if literal_text(&args[1]).as_deref() == Some("16") => {
                Ex::atom(format!("((int --of uint32 (\"0x\" + {})) | each {{ if $it > 2147483647 {{ $it - 4294967296 }} else {{ $it }} }})", self.expr(&args[0]).wrapped()))
            }
            ("convert", "toint32" | "toint64", 2) => match literal_text(&args[1]).as_deref() {
                Some("16") => Ex::atom(format!("(int (\"0x\" + {}))", self.expr(&args[0]).wrapped())),
                Some("10") => Ex::atom(super::whole_cast(super::whole_type(method.trim_start_matches("to")).flatten(), &w(0))),
                _ => return None,
            },
            ("convert", "todouble", 1) => Ex::atom(format!("(dotnet-call Convert.ToDouble 1 float {})", w(0))),
            ("convert", "tostring", 1) => Ex::atom(format!("(str {})", w(0))),
            ("convert", "toboolean", 1) => Ex::atom(format!("(dotnet-call Convert.ToBoolean 1 bool {})", w(0))),
            ("bitconverter", "getbytes", 1) => {
                // (A whole number's 8 bytes, or 4 for an [int], least first as .NET's on these computers)
                let size = match &args[0] {
                    Expr::Cast(ty, _) if matches!(ty.to_lowercase().as_str(), "int" | "int32" | "system.int32") => 4,
                    _ => 8,
                };
                Ex::atom(format!("(bytes --int{} {})", size * 8, w(0)))
            }
            ("bitconverter", "toint32" | "toint64" | "touint32", 1 | 2) => {
                let at = args.get(1).map(|a| self.expr(a).wrapped()).unwrap_or_else(|| "0".into());
                let size = if method.ends_with("32") { 4 } else { 8 };
                let number = format!("(bytes -d --int{} ({} | skip {at} --keep-nulls | list))", size * 8, self.expr(&args[0]).wrapped());
                // (Unsigned: the same bits read as a number that isn't negative)
                let number = if method == "touint32" { format!("(({number} + 4294967296) % 4294967296)") } else { number };
                // (Too few bytes from the start fail as .NET's throws: checked first)
                let name = match method { "toint32" => "ToInt32", "toint64" => "ToInt64", _ => "ToUInt32" };
                Ex::atom(format!("(dotnet-check BitConverter.{name} {} {} {at}; {number})", args.len(), w(0)))
            }
            ("bitconverter", "tostring", 1) => Ex::atom(format!("({} | each {{ format \"{{0:X2}}\" $it }} | join \"-\")", self.expr(&args[0]).wrapped())),
            ("timespan", "fromseconds" | "fromminutes" | "fromhours" | "fromdays" | "frommilliseconds", 1) => {
                let unit = method.trim_start_matches("from");
                let unit = if unit == "milliseconds" { "ms" } else { unit };
                Ex::atom(format!("(span --{unit} {})", w(0)))
            }
            ("timespan", "parse", 1) => Ex::atom(format!("(dotnet-call TimeSpan.Parse 1 span {})", w(0))),
            ("datetime", "parse", n) => Ex::atom(format!("(dotnet-call DateTime.Parse {n} date --parse {})", w(0))),
            ("datetime", "parseexact", n) => Ex::atom(format!("(dotnet-call DateTime.ParseExact {n} date --parse {})", w(0))),
            // (A month or year out of range fails as .NET's throws: checked first)
            ("datetime", "daysinmonth", 2) => Ex::atom(format!("(dotnet-check DateTime.DaysInMonth 2 {} {}; date-add --days -1 (date-add --months 1 (date --parse ((str {}) + \"-\" + (format \"{{0:D2}}\" {}) + \"-01\")))).day", w(0), w(1), w(0), w(1))),
            ("datetimeoffset", "fromunixtimeseconds", 1) => Ex::atom(format!("(date -u --unix {})", w(0))),
            ("process", "getcurrentprocess", 0) => Ex::atom("(ps --id $pid)"),
            ("process", "getprocessbyid", 1) => Ex::atom(format!("(dotnet-call Process.GetProcessById 1 ps --id {})", w(0))),
            ("process", "getprocessesbyname", 1) => Ex::atom(format!("(ps --name {} 2> /dev/null | list)", w(0))),
            ("process", "getprocesses", 0) => Ex::atom("(ps | list)"),
            // (.NET's Process.Start doesn't use the shell: never the computer's opener, a name that isn't a program fails)
            ("process", "start", n @ (1 | 2)) => Ex::atom(format!("(dotnet-call Process.Start {n} start --no-shell --passthru {}{})", w(0), if args.len() == 2 { format!(" --args {}", w(1)) } else { String::new() })),
            ("sha256" | "sha512" | "sha384" | "sha1" | "md5", "hashdata", 1) => Ex::atom(format!("(hash --bytes -a {short} {})", w(0))),
            ("sha256" | "sha512" | "sha384" | "sha1" | "md5", "create", 0) => Ex::atom(quote(&short)),
            ("array", "indexof", 2) => Ex::atom(format!("(index-of {} {})", w(1), w(0))),
            ("array", "reverse", 1) | ("array", "sort", 1) => return None,
            ("array", "empty", 0) => Ex::atom("[]"),
            // (EscapeUriString keeps a URI's : / ? # and the like, which url-encode escapes: refused, not changed)
            ("uri", "escapedatastring", 1) => Ex::atom(format!("(url-encode {})", w(0))),
            // (A form's encoding: a space is +)
            ("webutility" | "httputility", "urlencode", 1) => Ex::atom(format!("(url-encode {} | replace \"%20\" \"+\")", w(0))),
            // (A + is a space only in a form's encoding: UnescapeDataString keeps it)
            ("uri", "unescapedatastring", 1) => Ex::atom(format!("(url-decode ((str {}) | replace \"+\" \"%2B\"))", w(0))),
            ("webutility" | "httputility", "urldecode", 1) => Ex::atom(format!("(url-decode {})", w(0))),
            ("webutility" | "httputility", "htmldecode", 1) => Ex::atom(format!("(html-encode -d {})", w(0))),
            ("math", "pow", 2) => Ex::atom(format!("(math pow {} {})", w(0), w(1))),
            ("math", "sqrt" | "truncate" | "log" | "log10" | "exp", 1) => Ex::atom(format!("(math {method} {})", w(0))),
            ("math", "sign", 1) => Ex::atom(format!("(math sign {})", w(0))),
            ("math", "clamp", 3) => Ex::atom(format!("(math min (math max {} {}) {})", w(0), w(1), w(2))),
            ("string", "format", n) if !args.is_empty() => Ex::atom(format!("(dotnet-call String.Format {n} format {})", words.join(" "))),
            ("string", "concat", _) => Ex::atom(format!("([{}] | join \"\")", args.iter().map(|a| self.expr(a).text).collect::<Vec<_>>().join(", "))),
            ("string", "new", 2) => Ex::atom(format!("({} * {})", self.expr(&args[0]).wrapped(), self.expr(&args[1]).wrapped())),
            ("string", "compare", 2 | 3) => {
                let (a, b) = (self.expr(&args[0]).wrapped(), self.expr(&args[1]).wrapped());
                // (As .NET's culture orders text: by its letters ignoring case, then a small letter before its capital;
                // a third argument of $true ignores case. 2026-12-10: it ordered by the characters' codes, minding case)
                let ignore = match args.get(2).map(|a| self.switch_value(a)) {
                    None | Some(Some(false)) => false,
                    Some(Some(true)) => true,
                    Some(None) => return None,
                };
                if ignore {
                    Ex::atom(format!("(if {a} eqi {b} {{ 0 }} else if {a} lti {b} {{ -1 }} else {{ 1 }})"))
                } else {
                    Ex::atom(format!("(if {a} == {b} {{ 0 }} else if {a} < {b} {{ -1 }} else {{ 1 }})"))
                }
            }
            ("char", "isdigit", 1) => Ex::op(format!("(str {}) =~ '^\\d$'", w(0))),
            ("char", "isletter", 1) => Ex::op(format!("(str {}) =~ '^\\p{{L}}$'", w(0))),
            ("char", "iswhitespace", 1) => Ex::op(format!("(str {}) =~ '^\\s$'", w(0))),
            ("char", "isupper", 1) => Ex::op(format!("(str {}) =~ '^\\p{{Lu}}$'", w(0))),
            ("char", "islower", 1) => Ex::op(format!("(str {}) =~ '^\\p{{Ll}}$'", w(0))),
            ("char", "isletterordigit", 1) => Ex::op(format!("(str {}) =~ '^[\\p{{L}}\\d]$'", w(0))),
            ("console", "writeline", 0 | 1) => Ex::atom(format!("(print {})", w(0))),
            ("console", "write", 1) => Ex::atom(format!("(print -n {})", w(0))),
            ("console", "readline", 0) => Ex::atom("(read-line)"),
            ("threading.thread" | "thread", "sleep", 1) => Ex::atom(format!("(dotnet-check Thread.Sleep 1 {}; sleep ({} / 1000))", w(0), self.expr(&args[0]).wrapped())),
            _ => {
                let kind = kind_of_type(ty, args);
                if method == "new" {
                    return Some(match kind? {
                        Kind::List { .. } | Kind::Queue | Kind::Stack | Kind::Set { .. } => match (args.iter().find(|a| !matches!(a, Expr::Static(..) | Expr::Int(_))), collection_of(ty)) {
                            (Some(items), of) => Ex::atom(format!("({} | list{of})", self.expr(items).wrapped())),
                            (None, of) if of.is_empty() => Ex::atom("[]"),
                            (None, of) => Ex::atom(format!("(list{of})")),
                        },
                        Kind::Builder => match args.first().filter(|a| !matches!(a, Expr::Int(_))) {
                            Some(text) => Ex::atom(format!("(str {})", self.expr(text).wrapped())),
                            None => Ex::atom("\"\""),
                        },
                        Kind::Dict { .. } => Ex::atom("{}"),
                        Kind::Regex { .. } | Kind::Hasher(_) | Kind::Ref | Kind::Listener | Kind::ComShell | Kind::Shortcut | Kind::Date | Kind::Job | Kind::StartInfo | Kind::Stopwatch => return None,
                    });
                }
                return None;
            }
        })
    }

    /// Methods of values whose kind the translation doesn't know, by name: dates', processes' and the like.
    pub(super) fn more_method(&mut self, base: &str, lower: &str, words: &[String], args: &[Expr]) -> Option<Ex> {
        let w = |i: usize| words.get(i).cloned().unwrap_or_default();
        Some(match (lower, args.len()) {
            ("addseconds" | "addminutes" | "addhours" | "adddays" | "addmonths" | "addyears" | "addmilliseconds", 1) => {
                let unit = lower.trim_start_matches("add");
                let unit = if unit == "milliseconds" { "ms" } else { unit };
                Ex::atom(format!("(date-add --{unit} {} {base})", w(0)))
            }
            ("add", 1) if base.contains("date") => Ex::atom(format!("({base} + {})", w(0))),
            ("subtract", 1) => Ex::atom(format!("({base} - {})", w(0))),
            ("touniversaltime", 0) => Ex::atom(format!("(date -u {base})")),
            ("tolocaltime", 0) => Ex::atom(format!("(date {base})")),
            ("toshortdatestring", 0) => Ex::atom(format!("(format \"{{0:d}}\" {base})")),
            ("tolongdatestring", 0) => Ex::atom(format!("(format \"{{0:D}}\" {base})")),
            ("toshorttimestring", 0) => Ex::atom(format!("(format \"{{0:t}}\" {base})")),
            // (A file time counts 100 ns from 1601 UTC, where a date's ticks count from year 1 on its own clock;
            // ToBinary, which packs the date's kind into its ticks, isn't translated)
            ("tofiletime", 0) => Ex::atom(format!("((date -u {base}).ticks - 504911232000000000)")),
            ("tounixtimeseconds", 0) => Ex::atom(format!("{base}.unix")),
            ("tounixtimemilliseconds", 0) => Ex::atom(format!("((date -u {base}).ticks / 10000 - 62135596800000)")),
            ("kill", 0 | 1) | ("closemainwindow", 0) => Ex::atom(format!("(kill {base})")),
            ("waitforexit", 0) => Ex::atom(format!("(wait-pid {base})")),
            ("waitforexit", 1) => Ex::atom(format!("(wait-pid --timeout ({} / 1000) {base} 2> /dev/null; $? == 0)", w(0))),
            ("refresh" | "dispose" | "close" | "flush", 0) => Ex::atom("null"),
            ("lastindexof", 1) => Ex::atom(format!("({base} | index-of --last {})", w(0))),
            // (Text's methods from a start, failing as .NET's throw)
            ("indexof", 2 | 3) | ("lastindexof", 2) => Ex::atom(format!("(dotnet-string {} {} {})", method_name(lower), super::as_arg(base), words.join(" "))),
            ("isnullorempty", 0) => Ex::op(format!("(str {base}) == \"\"")),
            ("remove", 1 | 2) | ("insert", 2) => Ex::atom(format!("(dotnet-string {} {} {})", method_name(lower), super::as_arg(base), words.join(" "))),
            ("compareto", 1) => {
                let other = self.expr(&args[0]).wrapped();
                // (Ordered as .NET's culture orders text, small letters before capitals, as `<` orders text in a translated script)
                Ex::atom(format!("(if {base} == {other} {{ 0 }} else if {base} < {other} {{ -1 }} else {{ 1 }})"))
            }
            ("tochararray", 0) => Ex::atom(format!("(chars {base})")),
            ("normalize", 0) => Ex::atom(base.to_string()),
            // (A new list or map holding the same items, so changing it leaves the one it came from as it was)
            ("clone", 0) => Ex::atom(format!("(clone {base})")),
            ("toarray", 0) => Ex::atom(format!("(clone --to-array {base})")),
            ("getipproperties", 0) => Ex::atom(base.to_string()),
            ("totitlecase", 1) => Ex::atom(format!("(title-case {})", w(0))),
            _ => return None,
        })
    }

    pub(super) fn more_cast(&mut self, lower: &str, inner: &Expr) -> Option<Ex> {
        // (An array type keeps its [] in its short name: double[] isn't double)
        let short = match lower.strip_suffix("[]") {
            Some(element) => format!("{}[]", short_type(element)),
            None => short_type(lower),
        };
        let text = |s: &mut Self| s.expr(inner).wrapped();
        Some(match short.as_str() {
            "version" | "semver" | "semanticversion" => Ex::atom(format!("(version {})", text(self))),
            "datetime" | "datetimeoffset" => Ex::atom(format!("(date --parse {})", text(self))),
            "timespan" => Ex::atom(format!("(span {})", text(self))),
            "guid" | "uri" | "ipaddress" | "mailaddress" => Ex::atom(format!("(str {})", text(self))),
            "regex" => Ex::atom(format!("(str {})", text(self))),
            // ([char]0 is the character numbered 0, not the text "0": written as the character itself)
            "char" => match inner {
                Expr::Int(n) => match u32::try_from(*n).ok().and_then(char::from_u32) {
                    Some(c) => Ex::atom(quote(&c.to_string())),
                    None => Ex::atom(format!("(char {})", text(self))),
                },
                _ => Ex::atom(format!("(char {})", text(self))),
            },
            "char[]" => Ex::atom(format!("(chars {})", text(self))),
            // (A typed array is its own type, `Double[]`, and a collection its own, as GetType names them)
            "double[]" | "decimal[]" | "float[]" | "single[]" => Ex::atom(format!("({} | each {{ float $it }} | list{})", text(self), array_of(lower))),
            // (Each item refused out of the type's range, as the cast of one is)
            "int[]" | "long[]" | "int64[]" | "int32[]" | "byte[]" => {
                let element = super::whole_type(short.trim_end_matches("[]")).flatten();
                Ex::atom(format!("({} | each {{ {} }} | list{})", text(self), super::whole_cast(element, "$it").trim_start_matches('(').trim_end_matches(')'), array_of(lower)))
            }
            "list" | "arraylist" | "hashset" | "queue" | "stack" => {
                let of = crate::value::collection_type(lower).map(|t| format!(" --of {}", quote(&t))).unwrap_or_default();
                Ex::atom(format!("({} | list{of})", text(self)))
            }
            "object[]" => Ex::atom(format!("({} | list)", text(self))),
            "string[]" | "psobject[]" | "hashtable[]" | "pscustomobject[]" => Ex::atom(format!("({} | list{})", text(self), array_of(lower))),
            "bool[]" | "boolean[]" => Ex::atom(format!("({} | each {{ bool $it }} | list{})", text(self), array_of(lower))),
            "scriptblock" => Ex::atom(format!("(ps-block {})", text(self))),
            "ref" => match inner {
                Expr::Var(v) => Ex::atom(format!("(ref-make {})", quote(&self.var_name(&v.name)))),
                _ => return None,
            },
            "security.principal.windowsprincipal" | "windowsprincipal" => self.expr(inner),
            "intptr" | "uintptr" => Ex::atom(format!("(int {})", text(self))),
            "securestring" => self.expr(inner),
            _ => return None,
        })
    }
}


impl Emitter {
    /// A value as PowerShell's text inside a Proxy Terminal double-quoted string: written as it is, or a variable's
    /// value filled in as it runs.
    fn ps_value(&mut self, value: &Expr) -> String {
        match literal_text(value) {
            Some(v) => escape_text(&crate::translate::ps_quoted(&v)),
            None => {
                let ex = self.expr(value).wrapped();
                let doubled: String = crate::translate::PS_SINGLE_QUOTES.iter().map(|q| format!(" | replace \"{q}\" \"{q}{q}\"")).collect();
                format!("'$(str {ex}{doubled})'")
            }
        }
    }
}
