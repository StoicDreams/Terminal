//! The values commands pass each other: text, numbers, true and false, null, lists, maps, files and blocks.

use crate::ast::Block;
use std::cmp::Ordering;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

/// A map keeps its keys in the order they were added, as PowerShell's ordered maps and JSON objects read do. A map
/// written as one (`{a: 1}`, PowerShell's `@{}`) is a table of keys; one a command gives (a record) or made as an
/// object is an object, which a translated script prints as PowerShell prints each.
#[derive(Clone, Debug, Default)]
pub struct Map(pub Vec<(String, Value)>, pub MapKind);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapKind {
    /// A record: a command's, or PowerShell's [pscustomobject]
    #[default]
    Object,
    /// Keys and values, as PowerShell's hashtable
    Table,
    /// Keys and values, as PowerShell's `[ordered]` dictionary: a table, named as its own type
    Ordered,
    /// The `splat` command's words (its one key, Splat), which a command given it takes as arguments of their own:
    /// made by that command alone, so data shaped like one (JSON's `{"Splat": [...]}`) stays data
    Splat,
    /// A regex match's Groups, by number and name: a collection PowerShell enumerates as its groups, so
    /// `$results.Matches.Groups[1]` is the first match's group 1
    Groups,
}

impl MapKind {
    /// Whether it's keys and values (a hashtable or an ordered dictionary), not an object.
    pub fn is_table(self) -> bool {
        matches!(self, MapKind::Table | MapKind::Ordered)
    }

    /// The .NET type a map of this kind stands for, which PowerShell writes it as when it's text.
    pub fn type_name(self) -> &'static str {
        match self {
            MapKind::Object => "System.Management.Automation.PSCustomObject",
            MapKind::Table | MapKind::Splat => "System.Collections.Hashtable",
            MapKind::Ordered => "System.Collections.Specialized.OrderedDictionary",
            MapKind::Groups => "System.Text.RegularExpressions.GroupCollection",
        }
    }
}

impl PartialEq for Map {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

/// An argument a splat gives (`@name`) that isn't only a value, kept whole until what takes it is known, since a
/// function, a program and a built-in command are each given it their own way.
pub enum Given {
    /// A parameter's name, as written in the $args it came from (`-c`, or `-m:` with the value after it)
    Word(String, Option<Value>),
    /// A hashtable's key and value
    Pair(String, Value),
}

impl Given {
    pub fn value(self) -> Value {
        let mut map = Map(Vec::new(), MapKind::Splat);
        match self {
            Given::Word(word, value) => {
                map.insert("Word", Value::Str(word));
                if let Some(value) = value {
                    map.insert("Value", value);
                }
            }
            Given::Pair(name, value) => {
                map.insert("Pair", Value::Str(name));
                map.insert("Value", value);
            }
        }
        Value::map(map)
    }

    pub fn of(value: &Value) -> Option<Given> {
        let Value::Map(map) = value else { return None };
        let map = map.borrow();
        if map.1 != MapKind::Splat {
            return None;
        }
        let held = map.get("Value").cloned();
        match (map.get("Word"), map.get("Pair")) {
            (Some(word), _) => Some(Given::Word(word.to_text(), held)),
            (_, Some(name)) => Some(Given::Pair(name.to_text(), held.unwrap_or_default())),
            _ => None,
        }
    }

    /// As the words a built-in command takes: `-name value`, a true one its name alone, a false one left out.
    pub fn words(self) -> Vec<(Value, bool)> {
        match self {
            Given::Word(word, value) => std::iter::once((Value::Str(word), true)).chain(value.map(|v| (v, false))).collect(),
            Given::Pair(_, Value::Bool(false)) => Vec::new(),
            Given::Pair(name, Value::Bool(true)) => vec![(Value::Str(format!("-{name}")), true)],
            Given::Pair(name, value) => vec![(Value::Str(format!("-{name}")), true), (value, false)],
        }
    }
}

impl Map {
    pub fn new() -> Self {
        Self(Vec::new(), MapKind::Object)
    }

    /// A regex match's groups (`MapKind::Groups`).
    pub fn groups() -> Self {
        Self(Vec::new(), MapKind::Groups)
    }

    /// A map of keys and values, as a map written `{a: 1}` is.
    pub fn table() -> Self {
        Self(Vec::new(), MapKind::Table)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// The value at `key`, or the one whose key matches it ignoring case, as PowerShell's maps find theirs.
    pub fn get_loose(&self, key: &str) -> Option<&Value> {
        self.get(key)
            .or_else(|| self.0.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v))
    }

    pub fn insert(&mut self, key: impl Into<String>, value: Value) {
        let key = key.into();
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = value,
            None => self.0.push((key, value)),
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let at = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(at).1)
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.iter().map(|(k, _)| k)
    }
}

/// What kind of thing a file value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    File,
    Dir,
    Link,
}

impl FileKind {
    pub fn name(self) -> &'static str {
        match self {
            FileKind::File => "file",
            FileKind::Dir => "dir",
            FileKind::Link => "link",
        }
    }
}

/// A file or folder, as `ls` and `stat` give it.
#[derive(Clone, Debug, PartialEq)]
pub struct FileInfo {
    /// Its name, or the path it was listed by when that's how it was asked for
    pub name: String,
    /// Its whole path
    pub path: PathBuf,
    pub kind: FileKind,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl FileInfo {
    /// The file at `path` (whole), named `name`, read from the disk. A link is described as what it points to,
    /// except its kind.
    pub fn read(path: &Path, name: String) -> std::io::Result<Self> {
        let link = std::fs::symlink_metadata(path)?;
        let meta = std::fs::metadata(path).unwrap_or_else(|_| link.clone());
        let kind = if meta.is_dir() {
            FileKind::Dir
        } else if link.file_type().is_symlink() && !meta.is_file() {
            FileKind::Link
        } else {
            FileKind::File
        };
        Ok(Self {
            name,
            path: path.to_path_buf(),
            kind,
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified: meta.modified().ok(),
        })
    }

    /// One of its fields by name, as `$file.name` reads it. PowerShell's names are known too, for scripts written
    /// by hand from PowerShell's.
    pub fn field(&self, name: &str) -> Option<Value> {
        let path = &self.path;
        Some(match name.to_lowercase().as_str() {
            // (PowerShell's Name is the file's own name, however it was listed)
            "name" if powershell_text() => Value::Str(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.name.clone())),
            "name" => Value::Str(self.name.clone()),
            "path" | "fullname" => Value::Str(path_text(path)),
            "dir" | "directoryname" => Value::Str(path.parent().map(path_text).unwrap_or_default()),
            "ext" | "extension" => Value::Str(
                path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default(),
            ),
            "stem" | "basename" => Value::Str(
                path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            ),
            "kind" => Value::Str(self.kind.name().into()),
            "size" | "length" => Value::Int(self.size as i64),
            "modified" | "lastwritetime" => Value::Str(self.modified.map(utc_text).unwrap_or_default()),
            "is_dir" | "psiscontainer" => Value::Bool(self.kind == FileKind::Dir),
            "is_file" => Value::Bool(self.kind == FileKind::File),
            // (A folder's folder, and a file's, as .NET's DirectoryInfo.Parent and FileInfo.Directory; none at the root)
            "parent" if self.kind == FileKind::Dir => self.folder(),
            "directory" if self.kind != FileKind::Dir => self.folder(),
            // (Its mode bits on Linux and macOS, as .NET's UnixFileMode)
            "unixfilemode" => Value::Int(unix_mode(path)),
            _ => return None,
        })
    }

    /// The folder it's in, or null for a root.
    fn folder(&self) -> Value {
        let Some(folder) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) else { return Value::Null };
        let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path_text(folder));
        FileInfo::read(folder, name).map(|info| Value::File(Rc::new(info))).unwrap_or_default()
    }
}

fn unix_mode(path: &Path) -> i64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).map(|m| i64::from(m.permissions().mode() & 0o7777)).unwrap_or(0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        0
    }
}

/// A path as text, with the separators the computer uses.
pub fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A time as UTC text, `2026-12-09T10:20:30Z`, without a crate for dates.
pub fn utc_text(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (date, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(date);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// The calendar date `days` after 1970-01-01 (Howard Hinnant's algorithm).
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[derive(Clone, Debug, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    /// A list, held where every copy of the value sees it: see `Shared`
    List(Shared<Items>),
    /// A map, held as a list is
    Map(Shared<Map>),
    File(Rc<FileInfo>),
    Block(Rc<Block>),
    /// A moment, as PowerShell's DateTime: `date` gives one
    Date(crate::clock::Date),
    /// A length of time in seconds, as PowerShell's TimeSpan: a date taken from another gives one
    Span(f64),
    /// A version's numbers (`1.2.3`), as PowerShell's [version]: compared number by number
    Version(Vec<i64>),
}

/// A list's items or a map's entries, held once for every copy of the value that holds them. Proxy Terminal's own
/// scripts treat values as values: a change to part of one held elsewhere too copies it first (`unshared`), so no
/// other copy sees it. A script translated from PowerShell shares them as PowerShell shares its arrays, hashtables,
/// collections and objects: a change made through one variable, parameter, item or `$_` is seen through every other
/// holding it.
pub type Shared<T> = Rc<std::cell::RefCell<T>>;

/// A new shared list or map.
pub fn shared<T>(value: T) -> Shared<T> {
    Rc::new(std::cell::RefCell::new(value))
}

/// A list's items, and the .NET collection it stands for when it isn't a plain array (`Object[]`): a translated
/// script's `[List[int]]::new()` is ``System.Collections.Generic.List`1[System.Int32]``, which it's written as in text
/// and named by GetType and -is. It reads and changes as its `Vec` of items.
#[derive(Clone, Debug, Default)]
pub struct Items {
    pub values: Vec<Value>,
    /// The .NET type's full name, none for an array
    pub kind: Option<Rc<str>>,
    /// For a function's or script's $args, the items written as parameters' names (`-c`, `-m:`): PowerShell marks
    /// those, so `@args` passes them on as names, and the same text in quotes as a value
    pub names: Option<Rc<[String]>>,
}

impl Items {
    /// The .NET type it stands for: its collection's, else an array's.
    pub fn type_name(&self) -> &str {
        self.kind.as_deref().unwrap_or("System.Object[]")
    }
}

impl std::ops::Deref for Items {
    type Target = Vec<Value>;
    fn deref(&self) -> &Vec<Value> {
        &self.values
    }
}

impl std::ops::DerefMut for Items {
    fn deref_mut(&mut self) -> &mut Vec<Value> {
        &mut self.values
    }
}

impl From<Vec<Value>> for Items {
    fn from(values: Vec<Value>) -> Self {
        Items { values, kind: None, names: None }
    }
}

impl From<Items> for Vec<Value> {
    fn from(items: Items) -> Self {
        items.values
    }
}

impl IntoIterator for Items {
    type Item = Value;
    type IntoIter = std::vec::IntoIter<Value>;
    fn into_iter(self) -> Self::IntoIter {
        self.values.into_iter()
    }
}

/// The .NET name (as its type's ToString writes it) of the collection a PowerShell type literal names, when it's a
/// list-like collection a list stands for: `System.Collections.Generic.List[int]` is
/// ``System.Collections.Generic.List`1[System.Int32]``, `System.Collections.ArrayList` itself.
pub fn collection_type(ty: &str) -> Option<String> {
    let ty = ty.trim();
    let (base, args) = match ty.find('[') {
        Some(at) if ty.ends_with(']') => (&ty[..at], Some(&ty[at + 1..ty.len() - 1])),
        _ => (ty, None),
    };
    let short = base.rsplit('.').next().unwrap_or(base).to_lowercase();
    let generic = |space: &str, name: &str| -> Option<String> {
        let args = split_type_args(args?);
        let names: Vec<String> = args.iter().map(|a| dotnet_type_name(a)).collect();
        Some(format!("{space}.{name}`{}[{}]", names.len(), names.join(",")))
    };
    match (short.as_str(), args.is_some()) {
        ("list", true) => generic("System.Collections.Generic", "List"),
        ("linkedlist", true) => generic("System.Collections.Generic", "LinkedList"),
        ("queue", true) => generic("System.Collections.Generic", "Queue"),
        ("stack", true) => generic("System.Collections.Generic", "Stack"),
        ("hashset", true) => generic("System.Collections.Generic", "HashSet"),
        ("sortedset", true) => generic("System.Collections.Generic", "SortedSet"),
        ("collection", true) => generic("System.Collections.ObjectModel", "Collection"),
        ("observablecollection", true) => generic("System.Collections.ObjectModel", "ObservableCollection"),
        ("concurrentbag", true) => generic("System.Collections.Concurrent", "ConcurrentBag"),
        ("concurrentqueue", true) => generic("System.Collections.Concurrent", "ConcurrentQueue"),
        ("concurrentstack", true) => generic("System.Collections.Concurrent", "ConcurrentStack"),
        ("arraylist", false) => Some("System.Collections.ArrayList".into()),
        ("queue", false) => Some("System.Collections.Queue".into()),
        ("stack", false) => Some("System.Collections.Stack".into()),
        _ => None,
    }
}

/// A generic type's arguments (`string,int`, `string,List[int]`), split at its top level.
fn split_type_args(args: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (i, c) in args.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(args[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(args[start..].trim());
    parts
}

/// A PowerShell type literal's .NET name: its accelerator's (`int` is System.Int32), a collection's, or the name
/// with `System.` before it when it hasn't it.
pub fn dotnet_type_name(ty: &str) -> String {
    let ty = ty.trim();
    let ty = ty.strip_prefix('[').and_then(|t| t.strip_suffix(']')).unwrap_or(ty);
    if let Some(collection) = collection_type(ty) {
        return collection;
    }
    let known = match ty.to_lowercase().trim_start_matches("system.") {
        "int" | "int32" => "System.Int32",
        "long" | "int64" => "System.Int64",
        "short" | "int16" => "System.Int16",
        "byte" => "System.Byte",
        "string" => "System.String",
        "char" => "System.Char",
        "bool" | "boolean" => "System.Boolean",
        "double" => "System.Double",
        "float" | "single" => "System.Single",
        "decimal" => "System.Decimal",
        "object" => "System.Object",
        "datetime" => "System.DateTime",
        "timespan" => "System.TimeSpan",
        "version" => "System.Version",
        "guid" => "System.Guid",
        "hashtable" | "collections.hashtable" => "System.Collections.Hashtable",
        "psobject" | "pscustomobject" => "System.Management.Automation.PSObject",
        "scriptblock" => "System.Management.Automation.ScriptBlock",
        _ => "",
    };
    if !known.is_empty() {
        known.into()
    } else if ty.to_lowercase().starts_with("system.") {
        ty.into()
    } else {
        format!("System.{ty}")
    }
}

/// What a shared list or map holds, taken out when nothing else holds it, else copied.
pub fn owned<T: Clone>(held: Shared<T>) -> T {
    Rc::try_unwrap(held).map(std::cell::RefCell::into_inner).unwrap_or_else(|held| held.borrow().clone())
}

/// Whether a change to part of a value is made where it is, seen by every copy holding it, as PowerShell's
/// reference types are changed: while a translated script runs.
pub fn changes_shared() -> bool {
    powershell_text()
}

/// Makes a list or map this copy's own before it's changed, when others hold it too and changes aren't shared, so
/// Proxy Terminal's own values stay values.
pub fn unshared<T: Clone>(held: &mut Shared<T>) {
    if Rc::strong_count(held) > 1 && !changes_shared() {
        let copy = held.borrow().clone();
        *held = shared(copy);
    }
}

thread_local! {
    /// The lists and maps each deep reading of a value (its text, its JSON, a comparison ...) is inside, by the
    /// reading's name
    static WALKS: std::cell::RefCell<Vec<(&'static str, *const ())>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A deep reading of a value inside one of its lists or maps, which it leaves when dropped.
pub struct Walking(bool);

impl Drop for Walking {
    fn drop(&mut self) {
        if self.0 {
            WALKS.with(|walks| walks.borrow_mut().pop());
        }
    }
}

/// Where a value written as text in a translated script is: on its own, an item of a list, or a field of an object.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Within {
    Top,
    List,
    Object,
}

/// Enters a list or map on the deep reading named `walk` (any other value is entered at once). `None` when that
/// reading is already inside it: the value holds itself, as a translated script's shared hashtable or list can
/// (`$h.Me = $h`), and reading on would never end, so the reading stops there.
pub fn walk_into(walk: &'static str, value: &Value) -> Option<Walking> {
    let at = match value {
        Value::List(items) => Rc::as_ptr(items).cast::<()>(),
        Value::Map(map) => Rc::as_ptr(map).cast::<()>(),
        _ => return Some(Walking(false)),
    };
    WALKS.with(|walks| {
        let mut walks = walks.borrow_mut();
        if walks.iter().any(|(w, p)| *w == walk && *p == at) {
            return None;
        }
        walks.push((walk, at));
        Some(Walking(true))
    })
}

thread_local! {
    static POWERSHELL_TEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While a script translated from PowerShell runs, true and false are written True and False, as PowerShell writes
/// them. Gives what it was, to put back.
pub fn set_powershell_text(on: bool) -> bool {
    POWERSHELL_TEXT.with(|flag| flag.replace(on))
}

/// Whether a script translated from PowerShell is running.
pub fn powershell_text() -> bool {
    POWERSHELL_TEXT.with(std::cell::Cell::get)
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        equals(self, other)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Value::Str(text.to_string())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Value::Str(text)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<i64> for Value {
    fn from(n: i64) -> Self {
        Value::Int(n)
    }
}

impl Value {
    /// A list of these items.
    pub fn list(items: Vec<Value>) -> Value {
        Value::List(shared(Items::from(items)))
    }

    /// A list standing for a .NET collection of this type (its full name).
    pub fn collection(items: Vec<Value>, kind: &str) -> Value {
        Value::List(shared(Items { values: items, kind: Some(Rc::from(kind)), names: None }))
    }

    /// A value of this map.
    pub fn map(map: Map) -> Value {
        Value::Map(shared(map))
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "text",
            Value::List(_) => "list",
            Value::Map(_) => "map",
            Value::File(_) => "file",
            Value::Block(_) => "block",
            Value::Date(_) => "date",
            Value::Span(_) => "span",
            Value::Version(_) => "version",
        }
    }

    /// Whether a condition holding it succeeds: not false, null, zero, empty text or an empty list or map.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(n) => *n != 0,
            Value::Float(f) => *f != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::List(l) => !l.borrow().is_empty(),
            Value::Map(m) => !m.borrow().0.is_empty(),
            Value::File(_) | Value::Block(_) | Value::Date(_) | Value::Version(_) => true,
            Value::Span(s) => *s != 0.0,
        }
    }

    /// The value as text, as a program is handed it or a string fills it in: a list's items joined by spaces, a
    /// file's path, a map as JSON, null as nothing.
    pub fn to_text(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(b) if POWERSHELL_TEXT.with(std::cell::Cell::get) => if *b { "True".into() } else { "False".into() },
            Value::Bool(b) => b.to_string(),
            Value::Int(n) => n.to_string(),
            Value::Float(f) if POWERSHELL_TEXT.with(std::cell::Cell::get) => powershell_float(*f),
            Value::Float(f) => float_text(*f),
            Value::Str(s) => s.clone(),
            // (A list holding itself is written once, its place in itself as its type's name)
            Value::List(_) if powershell_text() => self.powershell_text_in(Within::Top),
            Value::List(items) => match walk_into("text", self) {
                Some(_walking) => items.borrow().iter().map(Value::to_text).collect::<Vec<_>>().join(" "),
                None => "System.Object[]".into(),
            },
            // (A map standing for a .NET object that writes itself as text, as an IP address does)
            Value::Map(map) if map.borrow().get("ToString").is_some_and(|v| matches!(v, Value::Str(_))) => map.borrow().get("ToString").map(Value::to_text).unwrap_or_default(),
            Value::Map(_) if powershell_text() => self.powershell_text_in(Within::Top),
            Value::Map(_) => crate::json::write(self, false),
            Value::File(f) => path_text(&f.path),
            Value::Block(b) => format!("{{{}}}", b.source),
            Value::Date(d) => d.format(""),
            Value::Span(s) => crate::clock::span_text(*s),
            Value::Version(v) => v.iter().map(i64::to_string).collect::<Vec<_>>().join("."),
        }
    }

    /// A value as text where it's a field of an object (or a dictionary entry's value) in a translated script: a list or
    /// hashtable by its type's name.
    pub fn member_text(&self) -> String {
        self.powershell_text_in(Within::Object)
    }

    /// A list or map as text in a translated script, as .NET's ToString writes it there: a list's items joined by
    /// spaces (a list in it by its type's name, an object as nothing), a hashtable by its type's name, an object as
    /// `@{name=value; ...}` (a list or hashtable in it by its type's name, an object as nothing).
    fn powershell_text_in(&self, within: Within) -> String {
        match self {
            Value::Map(map) if map.borrow().get("ToString").is_some_and(|v| matches!(v, Value::Str(_))) => self.to_text(),
            // (A collection in another, or met again inside itself, by its type's name)
            Value::List(items) if within != Within::Top => items.borrow().type_name().into(),
            Value::List(items) => match walk_into("text", self) {
                Some(_walking) => items.borrow().iter().map(|item| item.powershell_text_in(Within::List)).collect::<Vec<_>>().join(" "),
                None => items.borrow().type_name().into(),
            },
            Value::Map(map) if map.borrow().1 != MapKind::Object => map.borrow().1.type_name().into(),
            // (PowerShell's object is empty text among a list's items or another object's fields)
            Value::Map(_) if within != Within::Top => String::new(),
            Value::Map(map) => match walk_into("text", self) {
                Some(_walking) => {
                    let map = map.borrow();
                    let fields: Vec<String> = map.0.iter().filter(|(k, _)| !matches!(k.as_str(), "ToString" | "PSView" | "Secret")).map(|(k, v)| format!("{k}={}", v.powershell_text_in(Within::Object))).collect();
                    format!("@{{{}}}", fields.join("; "))
                }
                None => "@{...}".into(),
            },
            other => other.to_text(),
        }
    }

    /// The lines it shows as when printed: each item of a list on its own, a file by its name, null as none.
    pub fn display_lines(&self, out: &mut Vec<String>) {
        // (A list or map holding itself shows once: where it's met again, as its kind)
        let Some(_walking) = walk_into("lines", self) else {
            out.push(format!("[{}]", self.type_name()));
            return;
        };
        match self {
            Value::Null => {}
            Value::List(items) => items.borrow().iter().for_each(|item| item.display_lines(out)),
            Value::File(f) => out.push(f.name.clone()),
            Value::Map(map) => {
                let map = map.borrow();
                let mut line = String::from("{");
                for (i, (k, v)) in map.0.iter().enumerate() {
                    let _ = write!(line, "{}{}: {}", if i > 0 { ", " } else { "" }, k, v.short_text());
                }
                line.push('}');
                out.push(line);
            }
            other => out.push(other.to_text()),
        }
    }

    /// Text for a value inside a map or list shown on one line.
    fn short_text(&self) -> String {
        let Some(_walking) = walk_into("short", self) else { return format!("[{}]", self.type_name()) };
        match self {
            Value::Str(s) => format!("{s:?}"),
            Value::List(items) => {
                format!("[{}]", items.borrow().iter().map(Value::short_text).collect::<Vec<_>>().join(", "))
            }
            Value::Map(_) => crate::json::write(self, false),
            Value::Null => "null".into(),
            other => other.to_text(),
        }
    }

    /// Its items, when a list, or itself as the only one (none for null), as commands take their input.
    pub fn into_items(self) -> Vec<Value> {
        match self {
            Value::List(items) => owned(items).values,
            Value::Null => Vec::new(),
            // (A match's groups go on as each group in PowerShell, as its GroupCollection does)
            Value::Map(groups) if groups.borrow().1 == MapKind::Groups && powershell_text() => owned(groups).0.into_iter().map(|(_, g)| g).collect(),
            other => vec![other],
        }
    }

    /// The value as a number, when it is one or is text that reads as one.
    pub fn as_number(&self) -> Option<Number> {
        match self {
            Value::Int(n) => Some(Number::Int(*n)),
            Value::Float(f) => Some(Number::Float(*f)),
            Value::Bool(b) => Some(Number::Int(i64::from(*b))),
            Value::Str(s) => parse_number(s.trim()),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self.as_number()? {
            Number::Int(n) => Some(n),
            // (One too large for a whole number isn't one, rather than the largest)
            Number::Float(f) if (-9.223_372_036_854_776e18..9.223_372_036_854_776e18).contains(&f.round()) => Some(f.round() as i64),
            Number::Float(_) => None,
        }
    }

    /// A field of a map or file, or a list's count, as `$value.name` reads it. `count` is how many a value is (a
    /// list's items, a map's keys, one of anything else, none of null), `length` text's characters too, and a
    /// map's `keys` and `values` are lists, unless the map has keys of those names.
    pub fn field(&self, name: &str) -> Option<Value> {
        let lower = name.to_lowercase();
        if let Value::Map(map) = self {
            let map = map.borrow();
            if let Some(found) = map.get_loose(name).or_else(|| map.get_loose(powershell_name(&map, name)?)) {
                return Some(found.clone());
            }
        }
        match (self, lower.as_str()) {
            (Value::Null, "count" | "length") => return Some(Value::Int(0)),
            // (PowerShell's object is one, where its hashtable counts its keys)
            (Value::Map(map), "count" | "length") if map.borrow().1 == MapKind::Object && powershell_text() => return Some(Value::Int(1)),
            (Value::Map(map), "count" | "length") => return Some(Value::Int(map.borrow().0.len() as i64)),
            (Value::Map(map), "keys") => return Some(Value::list(map.borrow().keys().map(|k| Value::Str(k.clone())).collect())),
            (Value::Map(map), "values") => return Some(Value::list(map.borrow().0.iter().map(|(_, v)| v.clone()).collect())),
            (Value::Str(s), "length") => return Some(Value::Int(s.chars().count() as i64)),
            (Value::Str(_) | Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Block(_) | Value::Date(_) | Value::Span(_) | Value::Version(_), "count") => return Some(Value::Int(1)),
            (Value::File(_), "count") => return Some(Value::Int(1)),
            _ => {}
        }
        match self {
            Value::Map(_) => None,
            Value::File(file) => file.field(name),
            Value::Date(date) => date_field(date, &lower),
            Value::Span(secs) => span_field(*secs, &lower),
            Value::Version(numbers) => {
                let at = match lower.as_str() {
                    "major" => 0,
                    "minor" => 1,
                    "build" => 2,
                    "revision" => 3,
                    _ => return None,
                };
                Some(Value::Int(numbers.get(at).copied().unwrap_or(-1)))
            }
            Value::List(items) if lower == "count" || lower == "length" => Some(Value::Int(items.borrow().len() as i64)),
            // A field of every item, as PowerShell's member enumeration gives (a list holding itself read once)
            Value::List(items) => {
                let _walking = walk_into("field", self)?;
                let mut found: Vec<Value> = items.borrow().iter().filter_map(|item| item.field(name)).collect();
                // (In PowerShell a field that is a list gives its items: `$results.Matches` is every match, not a list
                // of each result's, 2026-12-10: `.Matches[0].Groups[1]` read nothing, and a Publish's version went
                // back to 0.0.1)
                if powershell_text() {
                    found = found.into_iter().flat_map(|v| match v {
                        Value::List(inner) => owned(inner).values,
                        Value::Map(groups) if groups.borrow().1 == MapKind::Groups => owned(groups).0.into_iter().map(|(_, g)| g).collect(),
                        other => vec![other],
                    }).collect();
                }
                if found.is_empty() { None } else { Some(Value::list(found)) }
            }
            _ => None,
        }
    }

    /// An item of a list (from the end when negative), a map's value by key, or a character of text.
    pub fn index(&self, at: &Value) -> Option<Value> {
        match self {
            Value::List(items) => {
                if let Value::List(many) = at {
                    // (Indexes in a list holding itself are read once)
                    let _walking = walk_into("index", at)?;
                    return Some(Value::list(many.borrow().iter().filter_map(|i| self.index(i)).collect()));
                }
                let items = items.borrow();
                let i = at.as_int()?;
                let i = if i < 0 { items.len() as i64 + i } else { i };
                items.get(usize::try_from(i).ok()?).cloned()
            }
            Value::Map(map) => map.borrow().get_loose(&at.to_text()).cloned(),
            Value::Str(s) => {
                let i = at.as_int()?;
                let count = s.chars().count() as i64;
                let i = if i < 0 { count + i } else { i };
                s.chars().nth(usize::try_from(i).ok()?).map(|c| Value::Str(c.to_string()))
            }
            Value::File(_) => self.field(&at.to_text()),
            _ => None,
        }
    }
}

/// The PowerShell property an object's (or hashtable's) field stands for when it has that and not the field: a
/// translated script reads and sets a file's `.FullName` as `.path` (and `.BaseName` as `.stem` ...), which an object
/// of its own with a FullName answers too (2026-12-10: a Pester configuration's Filter.FullName, and an object's FullName, were
/// set and read as a `path` it hadn't).
pub fn powershell_name(map: &Map, field: &str) -> Option<&'static str> {
    if !powershell_text() {
        return None;
    }
    let name = match field {
        "path" => "FullName",
        "stem" => "BaseName",
        "ext" => "Extension",
        "dir" => "DirectoryName",
        "modified" => "LastWriteTime",
        "is_dir" => "PSIsContainer",
        _ => return None,
    };
    map.get_loose(name).is_some().then_some(name)
}

/// A version's numbers from text (`1.2`, `v1.2.3`, `1.2.3.4`), as [version] reads it; none for text that isn't one.
pub fn parse_version(text: &str) -> Option<Vec<i64>> {
    let text = text.trim();
    let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let numbers: Option<Vec<i64>> = text.split('.').map(|n| n.parse::<i64>().ok().filter(|n| *n >= 0)).collect();
    numbers.filter(|n| (2..=4).contains(&n.len()))
}

/// Versions number by number, a missing number before any (1.2 < 1.2.0), as .NET orders them.
pub fn compare_versions(a: &[i64], b: &[i64]) -> Ordering {
    for i in 0..4 {
        let (x, y) = (a.get(i).copied().unwrap_or(-1), b.get(i).copied().unwrap_or(-1));
        match x.cmp(&y) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    Ordering::Equal
}

fn date_field(date: &crate::clock::Date, name: &str) -> Option<Value> {
    let p = date.parts();
    Some(match name {
        "year" => Value::Int(p.year),
        "month" => Value::Int(i64::from(p.month)),
        "day" => Value::Int(i64::from(p.day)),
        "hour" => Value::Int(i64::from(p.hour)),
        "minute" => Value::Int(i64::from(p.minute)),
        "second" => Value::Int(i64::from(p.second)),
        "millisecond" => Value::Int(i64::from(p.ms)),
        "dayofweek" => Value::Str(date.format("dddd")),
        "dayofyear" => Value::Int(
            crate::clock::days_from_civil(p.year, p.month, p.day) - crate::clock::days_from_civil(p.year, 1, 1) + 1,
        ),
        "date" => Value::Date(date.midnight()),
        "timeofday" => Value::Span((date.ms - date.midnight().ms) as f64 / 1000.0),
        // (.NET's ticks: tenths of a microsecond since the year 1)
        "ticks" => Value::Int((date.ms + i64::from(date.offset) * 60_000 + 62_135_596_800_000) * 10_000),
        "unix" => Value::Int(date.ms.div_euclid(1000)),
        _ => return None,
    })
}

fn span_field(secs: f64, name: &str) -> Option<Value> {
    // (The parts from its whole ticks, as .NET keeps a length of time, so 0.3 seconds is 300 milliseconds, not the
    // 299.99... dividing by 0.001 gives)
    let ticks = (secs.abs() * 10_000_000.0).round() as i64;
    let whole = |unit: i64, modulo: i64| {
        let n = ticks / unit % modulo;
        Value::Int(if secs < 0.0 { -n } else { n })
    };
    Some(match name {
        "totaldays" => Value::Float(secs / 86_400.0),
        "totalhours" => Value::Float(secs / 3600.0),
        "totalminutes" => Value::Float(secs / 60.0),
        "totalseconds" => Value::Float(secs),
        "totalmilliseconds" => Value::Float(secs * 1000.0),
        "days" => whole(864_000_000_000, i64::MAX),
        "hours" => whole(36_000_000_000, 24),
        "minutes" => whole(600_000_000, 60),
        "seconds" => whole(10_000_000, 60),
        "milliseconds" => whole(10_000, 1000),
        "ticks" => Value::Int((secs * 10_000_000.0).round() as i64),
        _ => return None,
    })
}

/// A number, kept whole when it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    Int(i64),
    Float(f64),
}

impl Number {
    pub fn as_f64(self) -> f64 {
        match self {
            Number::Int(n) => n as f64,
            Number::Float(f) => f,
        }
    }

    pub fn value(self) -> Value {
        match self {
            Number::Int(n) => Value::Int(n),
            Number::Float(f) => Value::Float(f),
        }
    }
}

/// Text as a number: whole (with `0x` for hexadecimal) or with a fraction or exponent.
pub fn parse_number(text: &str) -> Option<Number> {
    if text.is_empty() {
        return None;
    }
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok().map(Number::Int);
    }
    if let Ok(n) = text.parse::<i64>() {
        return Some(Number::Int(n));
    }
    let looks_numeric = text
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '-' | '+'))
        && text.chars().any(|c| c.is_ascii_digit());
    if looks_numeric { text.parse::<f64>().ok().map(Number::Float) } else { None }
}

/// A double as PowerShell writes it: 15 significant digits (.NET's G15), so 0.1 + 0.2 is 0.3, with E+ and E- forms
/// for very large and small numbers. Infinity is .NET's ∞ (-∞ below zero).
pub fn powershell_float(f: f64) -> String {
    if !f.is_finite() {
        return if f.is_nan() { "NaN".into() } else if f > 0.0 { "∞".into() } else { "-∞".into() };
    }
    if f == 0.0 {
        return "0".into();
    }
    let exponent = f.abs().log10().floor() as i32;
    let scientific = format!("{:.14e}", f);
    let (mantissa, exp) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exp: i32 = exp.parse().unwrap_or(exponent);
    if !(-4..15).contains(&exp) {
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        return format!("{mantissa}E{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    let decimals = (14 - exp).max(0) as usize;
    let text = format!("{f:.decimals$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text }
}

/// A float as text, whole ones without a fraction.
pub fn float_text(f: f64) -> String {
    if f.is_finite() && f == f.trunc() && f.abs() < 1e15 { format!("{}", f as i64) } else { format!("{f}") }
}

/// Whether two values are equal, numbers by value whatever their kind and text that reads as a number equal to it.
pub fn equals(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Null, _) | (_, Value::Null) => false,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Bool(x), Value::Str(s)) | (Value::Str(s), Value::Bool(x)) => s.eq_ignore_ascii_case(&x.to_string()),
        // (The same list or map is equal to itself without reading it, so one holding itself can be compared)
        (Value::List(x), Value::List(y)) if Rc::ptr_eq(x, y) => true,
        (Value::Map(x), Value::Map(y)) if Rc::ptr_eq(x, y) => true,
        // (A list or map holding itself, met again, is taken as equal there, so the comparison ends)
        (Value::List(x), Value::List(y)) => {
            let (Some(_a), Some(_b)) = (walk_into("equals", a), walk_into("equals-other", b)) else { return true };
            let (x, y) = (x.borrow(), y.borrow());
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| equals(a, b))
        }
        (Value::Map(x), Value::Map(y)) => {
            let (Some(_a), Some(_b)) = (walk_into("equals", a), walk_into("equals-other", b)) else { return true };
            let (x, y) = (x.borrow(), y.borrow());
            x.0.len() == y.0.len() && x.0.iter().zip(y.0.iter()).all(|((k, v), (l, w))| k == l && equals(v, w))
        }
        (Value::File(x), Value::File(y)) => x.path == y.path,
        (Value::File(f), Value::Str(s)) | (Value::Str(s), Value::File(f)) => path_text(&f.path) == *s,
        (Value::Block(x), Value::Block(y)) => Rc::ptr_eq(x, y),
        (Value::Date(_) | Value::Span(_) | Value::Version(_), _) | (_, Value::Date(_) | Value::Span(_) | Value::Version(_)) => {
            compare(a, b) == Some(Ordering::Equal)
        }
        _ => match (a.as_number(), b.as_number()) {
            (Some(x), Some(y)) => x.as_f64() == y.as_f64(),
            _ => false,
        },
    }
}

/// Whether two values are equal as PowerShell's -eq, -ne, -contains and -in find them, and a .NET collection's
/// Contains, IndexOf and Remove: while a translated script runs a hashtable or object is equal only to itself, as
/// .NET's reference types are (a map standing for a .NET value that writes itself as text, as an address, by its
/// value); else as `equals`.
pub fn equals_as_operator(a: &Value, b: &Value) -> bool {
    if powershell_text()
        && let (Value::Map(x), Value::Map(y)) = (a, b)
        && x.borrow().get("ToString").is_none()
    {
        return Rc::ptr_eq(x, y);
    }
    if powershell_text()
        && let (Value::List(x), Value::List(y)) = (a, b)
    {
        let Some(_walking) = walk_into("operator", a) else { return Rc::ptr_eq(x, y) };
        let (x, y) = (x.borrow(), y.borrow());
        return x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| equals_as_operator(a, b));
    }
    equals(a, b)
}

/// ASCII's spaces, punctuation and symbols in the order ICU's root collation (.NET's invariant culture) puts them.
const CULTURE_PUNCTUATION: &str = " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";

/// A character's place in the culture's order: its primary weight (what it is: space and punctuation, then digits,
/// then letters by their base letter), its accent, and whether it's a capital.
fn culture_key(c: char) -> (u32, u8, bool) {
    if let Some(at) = CULTURE_PUNCTUATION.find(c) {
        return (100 + at as u32, 0, false);
    }
    if c.is_control() {
        return (c as u32, 0, false);
    }
    if let Some(digit) = c.to_digit(10) {
        return (3_000_000 + digit, 0, false);
    }
    if c.is_alphabetic() {
        let upper = !c.is_lowercase() && c.is_uppercase();
        let lower = c.to_lowercase().next().unwrap_or(c);
        let (base, accent) = latin_base(lower);
        return if base.is_ascii_lowercase() { (4_000_000 + (base as u32 - 'a' as u32), accent, upper) } else { (5_000_000 + base as u32, accent, upper) };
    }
    // (Other punctuation and symbols: after ASCII's, before the digits)
    (1_000_000 + c as u32, 0, false)
}

/// A small Latin letter's base letter and its accent, numbered in the order the culture puts accents (none, acute,
/// grave, circumflex, ring, diaeresis, tilde, cedilla, stroke).
fn latin_base(c: char) -> (char, u8) {
    match c {
        'á' => ('a', 1), 'à' => ('a', 2), 'â' => ('a', 3), 'å' => ('a', 4), 'ä' => ('a', 5), 'ã' => ('a', 6),
        'ç' => ('c', 7),
        'é' => ('e', 1), 'è' => ('e', 2), 'ê' => ('e', 3), 'ë' => ('e', 5),
        'í' => ('i', 1), 'ì' => ('i', 2), 'î' => ('i', 3), 'ï' => ('i', 5),
        'ñ' => ('n', 6),
        'ó' => ('o', 1), 'ò' => ('o', 2), 'ô' => ('o', 3), 'ö' => ('o', 5), 'õ' => ('o', 6), 'ø' => ('o', 8),
        'ú' => ('u', 1), 'ù' => ('u', 2), 'û' => ('u', 3), 'ü' => ('u', 5),
        'ý' => ('y', 1), 'ÿ' => ('y', 5),
        _ => (c, 0),
    }
}

/// Text in the order .NET's culture (ICU's root collation) puts it, as PowerShell sorts and compares text: by what
/// each character is first (space, punctuation, digits, letters, `_` before `-`), then by accents, then, unless
/// `ignore_case`, small letters before capitals.
pub fn culture_order(a: &str, b: &str, ignore_case: bool) -> Ordering {
    let (x, y): (Vec<_>, Vec<_>) = (a.chars().map(culture_key).collect(), b.chars().map(culture_key).collect());
    x.iter().map(|k| k.0).cmp(y.iter().map(|k| k.0))
        .then_with(|| x.iter().map(|k| k.1).cmp(y.iter().map(|k| k.1)))
        .then_with(|| if ignore_case { Ordering::Equal } else { x.iter().map(|k| k.2).cmp(y.iter().map(|k| k.2)) })
}

/// How two values order: numbers by value (text that reads as one too), text by its characters (in a translated
/// PowerShell script, in the culture's order, as PowerShell orders it).
pub fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    // (A date, length of time or version compares with another, or with text that reads as one)
    match (a, b) {
        (Value::Date(x), Value::Date(y)) => return Some(x.ms.cmp(&y.ms)),
        (Value::Date(x), Value::Str(s)) => return crate::clock::parse(s, |_| x.offset).map(|y| x.ms.cmp(&y.ms)),
        (Value::Str(s), Value::Date(y)) => return crate::clock::parse(s, |_| y.offset).map(|x| x.ms.cmp(&y.ms)),
        (Value::Span(x), Value::Span(y)) => return x.partial_cmp(y),
        (Value::Span(x), Value::Str(s)) => return crate::clock::parse_span(s).and_then(|y| x.partial_cmp(&y)),
        (Value::Str(s), Value::Span(y)) => return crate::clock::parse_span(s).and_then(|x| x.partial_cmp(y)),
        (Value::Version(x), other) | (other, Value::Version(x)) => {
            let y = match other {
                Value::Version(y) => y.clone(),
                other => parse_version(&other.to_text())?,
            };
            let order = compare_versions(x, &y);
            return Some(if matches!(a, Value::Version(_)) { order } else { order.reverse() });
        }
        (Value::Date(_) | Value::Span(_), _) | (_, Value::Date(_) | Value::Span(_)) => return None,
        _ => {}
    }
    let numbers = match (a, b) {
        (Value::Str(_), Value::Str(_)) => None,
        _ => a.as_number().zip(b.as_number()),
    };
    if let Some((x, y)) = numbers {
        return x.as_f64().partial_cmp(&y.as_f64());
    }
    match (a, b) {
        (Value::Null, Value::Null) => Some(Ordering::Equal),
        (Value::Null, _) => Some(Ordering::Less),
        (_, Value::Null) => Some(Ordering::Greater),
        (Value::List(_), _) | (_, Value::List(_)) | (Value::Map(_), _) | (_, Value::Map(_)) => None,
        (Value::Str(x), Value::Str(y)) if powershell_text() => Some(culture_order(x, y, false)),
        _ => Some(a.to_text().cmp(&b.to_text())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_text_that_reads_as_one_are_equal_and_ordered_by_value() {
        assert!(equals(&Value::Int(3), &Value::Str("3".into())));
        assert!(equals(&Value::Float(3.0), &Value::Int(3)));
        assert!(!equals(&Value::Str("a".into()), &Value::Str("A".into())));
        assert_eq!(compare(&Value::Str("10".into()), &Value::Int(9)), Some(Ordering::Greater));
        assert_eq!(compare(&Value::Str("10".into()), &Value::Str("9".into())), Some(Ordering::Less));
        assert!(!equals(&Value::Null, &Value::Str(String::new())));
    }

    #[test]
    fn what_succeeds_as_a_condition() {
        for falsy in [Value::Null, Value::Bool(false), Value::Int(0), Value::Str(String::new()), Value::list(vec![])] {
            assert!(!falsy.truthy(), "{falsy:?}");
        }
        for truthy in [Value::Bool(true), Value::Int(-1), Value::Str("0".into()), Value::list(vec![Value::Null])] {
            assert!(truthy.truthy(), "{truthy:?}");
        }
    }

    #[test]
    fn values_as_text_and_as_printed_lines() {
        let list = Value::list(vec![Value::from("a"), Value::Int(2), Value::Float(2.5), Value::Null]);
        assert_eq!(list.to_text(), "a 2 2.5 ");
        let mut lines = Vec::new();
        list.display_lines(&mut lines);
        assert_eq!(lines, ["a", "2", "2.5"]);
        let mut map = Map::new();
        map.insert("name", Value::from("app"));
        map.insert("port", Value::Int(80));
        let mut lines = Vec::new();
        Value::map(map).display_lines(&mut lines);
        assert_eq!(lines, ["{name: \"app\", port: 80}"]);
    }

    #[test]
    fn indexes_count_from_the_end_when_negative_and_map_keys_match_loosely() {
        let list = Value::list(vec![Value::Int(1), Value::Int(2), Value::Int(3)]);
        assert_eq!(list.index(&Value::Int(-1)), Some(Value::Int(3)));
        assert_eq!(list.index(&Value::Int(5)), None);
        let mut map = Map::new();
        map.insert("Name", Value::from("x"));
        let map = Value::map(map);
        assert_eq!(map.field("name"), Some(Value::from("x")));
        assert_eq!(map.field("Count"), Some(Value::Int(1)));
        assert_eq!(map.field("keys"), Some(Value::list(vec![Value::from("Name")])));
        assert_eq!(Value::Null.field("count"), Some(Value::Int(0)));
        assert_eq!(Value::from("abc").field("Length"), Some(Value::Int(3)));
        assert_eq!(Value::from("abc").field("count"), Some(Value::Int(1)));
    }

    #[test]
    fn utc_text_of_known_times() {
        assert_eq!(utc_text(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        let leap = UNIX_EPOCH + std::time::Duration::from_secs(951_825_600 + 3661);
        assert_eq!(utc_text(leap), "2000-02-29T13:01:01Z");
    }

    #[test]
    fn doubles_are_written_as_powershell_writes_them() {
        assert_eq!(powershell_float(0.1 + 0.2), "0.3");
        assert_eq!(powershell_float(1.0 / 3.0), "0.333333333333333");
        assert_eq!(powershell_float(2.0), "2");
        assert_eq!(powershell_float(-1.5), "-1.5");
        assert_eq!(powershell_float(1e20), "1E+20");
        assert_eq!(powershell_float(0.00001234), "1.234E-05");
        assert_eq!(powershell_float(123456.789), "123456.789");
    }

    #[test]
    fn numbers_are_read_from_text() {
        assert_eq!(parse_number("42"), Some(Number::Int(42)));
        assert_eq!(parse_number("0x1F"), Some(Number::Int(31)));
        assert_eq!(parse_number("-2.5"), Some(Number::Float(-2.5)));
        assert_eq!(parse_number("1e3"), Some(Number::Float(1000.0)));
        assert_eq!(parse_number("e"), None);
        assert_eq!(parse_number("abc"), None);
    }

    #[test]
    fn a_lengths_parts_come_from_its_whole_ticks() {
        // (0.3 seconds was 299 milliseconds: dividing by 0.001 gave 299.99...)
        assert_eq!(Value::Span(0.3).field("Milliseconds"), Some(Value::Int(300)));
        assert_eq!(Value::Span(4.001).field("milliseconds"), Some(Value::Int(1)));
        let span = Value::Span(-93_784.5);
        let parts: Vec<Value> = ["Days", "Hours", "Minutes", "Seconds", "Milliseconds", "Ticks"].iter().map(|n| span.field(n).unwrap()).collect();
        assert_eq!(parts, [-1, -2, -3, -4, -500, -937_845_000_000].map(Value::Int));
        assert_eq!(span.field("TotalDays"), Some(Value::Float(-93_784.5 / 86_400.0)));
        assert_eq!(span.field("TotalMinutes"), Some(Value::Float(-93_784.5 / 60.0)));
        assert_eq!(span.field("TotalMilliseconds"), Some(Value::Float(-93_784_500.0)));
        assert_eq!(span.field("Weeks"), None);
    }

    #[test]
    fn a_dates_fields() {
        let date = Value::Date(crate::clock::Date::at(1_772_719_629_250, |_| -60));
        let field = |name: &str| date.field(name).unwrap();
        assert_eq!(
            ["Year", "Month", "Day", "Hour", "Minute", "Second", "Millisecond", "DayOfYear", "Unix"].map(field),
            [2026, 3, 5, 13, 7, 9, 250, 64, 1_772_719_629].map(Value::Int)
        );
        assert_eq!(field("DayOfWeek"), Value::from("Thursday"));
        assert_eq!(field("Date").to_text(), "03/05/2026 00:00:00");
        assert_eq!(field("TimeOfDay").to_text(), "13:07:09.2500000");
        assert_eq!(field("Ticks"), Value::Int(639_083_128_292_500_000));
        assert_eq!(date.field("Nothing"), None);
        assert_eq!(date.to_text(), "03/05/2026 13:07:09");
    }

    #[test]
    fn fields_and_indexes_of_every_kind_of_value() {
        let mut map = Map::table();
        map.insert("Name", Value::from("x"));
        map.insert("Name", Value::from("y"));
        map.insert("n", Value::Int(2));
        assert_eq!(map.remove("n"), Some(Value::Int(2)));
        assert_eq!(map.remove("n"), None);
        let map = Value::map(map);
        assert_eq!(map.field("values"), Some(Value::list(vec![Value::from("y")])));
        assert_eq!(map.field("keys"), Some(Value::list(vec![Value::from("Name")])));
        assert_eq!(map.field("NAME"), Some(Value::from("y")));
        assert_eq!(map.field("other"), None);
        assert_eq!(map.index(&Value::from("name")), Some(Value::from("y")));
        assert_eq!(Value::Version(vec![1, 2]).field("Minor"), Some(Value::Int(2)));
        assert_eq!(Value::Version(vec![1, 2]).field("Build"), Some(Value::Int(-1)));
        assert_eq!(Value::Version(vec![1, 2]).field("Patch"), None);
        let list = Value::list(vec![Value::from("a"), Value::from("b"), Value::from("c")]);
        assert_eq!(list.index(&Value::list(vec![Value::Int(0), Value::Int(-1), Value::Int(9)])), Some(Value::list(vec![Value::from("a"), Value::from("c")])));
        assert_eq!(list.index(&Value::Int(-4)), None);
        assert_eq!(list.field("Length"), Some(Value::Int(3)));
        assert_eq!(list.field("missing"), None);
        assert_eq!(Value::from("héllo").index(&Value::Int(1)), Some(Value::from("é")));
        assert_eq!(Value::from("héllo").index(&Value::Int(-1)), Some(Value::from("o")));
        assert_eq!(Value::from("hi").index(&Value::Int(5)), None);
        assert_eq!(Value::from("hi").index(&Value::from("x")), None);
        assert_eq!(Value::Int(5).index(&Value::Int(0)), None);
        assert_eq!(Value::Int(5).field("anything"), None);
        let file = Value::File(std::rc::Rc::new(FileInfo { name: "f.txt".into(), path: "/a/f.txt".into(), kind: FileKind::Link, size: 3, modified: None }));
        assert_eq!(file.field("count"), Some(Value::Int(1)));
        assert_eq!(file.index(&Value::from("ext")), Some(Value::from(".txt")));
        assert_eq!(file.field("kind"), Some(Value::from("link")));
        assert_eq!(file.field("modified"), Some(Value::from("")));
        assert_eq!(file.field("nothing"), None);
        assert_eq!(file.to_text(), path_text(Path::new("/a/f.txt")));
        assert_eq!(FileKind::Dir.name(), "dir");
    }

    #[cfg(unix)]
    #[test]
    fn a_files_unix_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::testing::temp_dir("unix-mode");
        let path = dir.join("f");
        std::fs::write(&path, "").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        let file = Value::File(std::rc::Rc::new(FileInfo::read(&path, "f".into()).unwrap()));
        assert_eq!(file.field("UnixFileMode"), Some(Value::Int(0o640)));
        let gone = Value::File(std::rc::Rc::new(FileInfo { name: "g".into(), path: dir.join("gone"), kind: FileKind::File, size: 0, modified: None }));
        assert_eq!(gone.field("unixfilemode"), Some(Value::Int(0)));
    }

    #[test]
    fn every_kind_has_its_name_and_text() {
        let block = Value::Block(std::rc::Rc::new(crate::parser::parse("echo hi").unwrap()));
        let kinds = [
            (Value::Null, "null"),
            (Value::from(true), "bool"),
            (Value::from(1i64), "int"),
            (Value::Float(1.5), "float"),
            (Value::from(String::from("t")), "text"),
            (Value::list(vec![]), "list"),
            (Value::map(Map::new()), "map"),
            (Value::File(std::rc::Rc::new(FileInfo { name: "f".into(), path: "f".into(), kind: FileKind::File, size: 0, modified: None })), "file"),
            (block.clone(), "block"),
            (Value::Date(crate::clock::Date::utc(0)), "date"),
            (Value::Span(1.0), "span"),
            (Value::Version(vec![1, 0]), "version"),
        ];
        for (value, name) in kinds {
            assert_eq!(value.type_name(), name);
        }
        assert_eq!(block.to_text(), "{echo hi}");
        let mut inner = Map::new();
        inner.insert("k", Value::list(vec![Value::Null, Value::from("s"), Value::list(vec![Value::Int(1)])]));
        inner.insert("m", Value::map(Map::new()));
        let mut lines = Vec::new();
        Value::map(inner).display_lines(&mut lines);
        assert_eq!(lines, ["{k: [null, \"s\", [1]], m: {}}"]);
        assert_eq!(Value::Float(f64::NAN).as_int(), None);
        assert_eq!(Value::Float(1e300).as_int(), None);
        assert_eq!(Value::Float(2.6).as_int(), Some(3));
    }

    #[test]
    fn doubles_as_powershell_writes_them() {
        assert_eq!(powershell_float(f64::NAN), "NaN");
        // (.NET's symbols for them, as pwsh writes [double]::PositiveInfinity)
        assert_eq!(powershell_float(f64::INFINITY), "∞");
        assert_eq!(powershell_float(f64::NEG_INFINITY), "-∞");
        assert_eq!(powershell_float(0.0), "0");
        assert_eq!(powershell_float(0.1 + 0.2), "0.3");
        assert_eq!(powershell_float(1e20), "1E+20");
        assert_eq!(powershell_float(1.5e-7), "1.5E-07");
    }

    #[test]
    fn every_kind_compares_and_equals_as_powershell_does() {
        let date = |text: &str| Value::Date(crate::clock::parse(text, |_| 0).unwrap());
        assert!(equals(&Value::Bool(true), &Value::Bool(true)) && !equals(&Value::Bool(true), &Value::Bool(false)));
        assert!(equals(&Value::Bool(true), &Value::from("True")) && equals(&Value::from("false"), &Value::Bool(false)));
        let file = |p: &str| Value::File(std::rc::Rc::new(FileInfo { name: "f".into(), path: p.into(), kind: FileKind::File, size: 0, modified: None }));
        assert!(equals(&file("/a"), &file("/a")) && !equals(&file("/a"), &file("/b")));
        assert!(equals(&file("/a"), &Value::from(path_text(Path::new("/a")).as_str())));
        let block = Value::Block(std::rc::Rc::new(crate::parser::parse("x").unwrap()));
        assert!(equals(&block, &block.clone()) && !equals(&block, &Value::Block(std::rc::Rc::new(crate::parser::parse("x").unwrap()))));
        let mut a = Map::new();
        a.insert("k", Value::Int(1));
        assert!(equals(&Value::map(a.clone()), &Value::map(a.clone())));
        assert!(!equals(&Value::list(vec![]), &Value::map(a)));
        assert!(!equals(&Value::from("x"), &Value::Int(1)));
        assert_eq!(compare(&date("2026-01-02"), &Value::from("2026-01-01")), Some(Ordering::Greater));
        assert_eq!(compare(&Value::from("2026-01-01"), &date("2026-01-02")), Some(Ordering::Less));
        assert_eq!(compare(&Value::Span(60.0), &Value::Span(30.0)), Some(Ordering::Greater));
        assert_eq!(compare(&Value::Span(60.0), &Value::from("00:01:00")), Some(Ordering::Equal));
        assert_eq!(compare(&Value::from("00:00:30"), &Value::Span(60.0)), Some(Ordering::Less));
        assert_eq!(compare(&Value::from("1.10"), &Value::Version(vec![1, 9])), Some(Ordering::Greater));
        assert_eq!(compare(&Value::Version(vec![1, 9]), &Value::from("x")), None);
        assert_eq!(compare(&date("2026-01-01"), &Value::Int(1)), None);
        assert_eq!(compare(&Value::Null, &Value::Null), Some(Ordering::Equal));
        assert_eq!(compare(&Value::Null, &Value::from("a")), Some(Ordering::Less));
        assert_eq!(compare(&Value::from("a"), &Value::Null), Some(Ordering::Greater));
        assert_eq!(compare(&Value::list(vec![]), &Value::from("a")), None);
        assert_eq!(compare(&Value::from("b"), &Value::from("a")), Some(Ordering::Greater));
        assert!(equals(&date("2026-01-01"), &Value::from("2026-01-01")));
    }

}
