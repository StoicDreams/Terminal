//! Pester's Should: the operators Proxy Terminal's runner has, failing the test with messages as Pester's read.

use super::{mock, stop};
use crate::ast::BinOp;
use crate::builtins::{Args, Call};
use crate::shell::{Flow, Out, Res, Shell, fold_case};
use crate::value::{MapKind, Value};

/// The operators that take the input as one collection (Pester's SupportsArrayInput); the others test each item.
const WHOLE: &[&str] = &["be", "beexactly", "benullorempty", "contain", "havecount"];

/// The operators known, by their names in small letters.
const OPERATORS: &[&str] = &[
    "be",
    "beexactly",
    "match",
    "matchexactly",
    "betrue",
    "befalse",
    "begreaterthan",
    "belessthan",
    "begreaterorequal",
    "belessorequal",
    "contain",
    "bein",
    "benullorempty",
    "havecount",
    "exist",
    "throw",
    "belike",
    "belikeexactly",
    "beoftype",
    "invoke",
];

/// `pester-should operator [--not] [--expected value] [--because text] [--actual value] ...`: fails (stopping the
/// test) unless the input (or --actual) passes the operator.
pub fn should(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let mut args = Args::parse(
        "pester-should",
        call.args,
        &call.bare,
        &["not", "expected=", "because=", "actual=", "times=", "exactly", "filter=", "scope=", "command=", "message=", "literal"],
    )?;
    let rest = args.take_rest();
    let Some(op) = rest.first().map(|o| o.to_text().to_lowercase()) else { return Err(Flow::Error("Should: needs an operator".into())) };
    if !OPERATORS.contains(&op.as_str()) {
        return Err(Flow::Error(format!("Should: no operator -{op}")));
    }
    let negate = args.has("not");
    let because = because(args.value("because"));
    if op == "invoke" {
        return match mock::should_invoke(shell, &args, negate, &because)? {
            Some(message) => Err(stop(shell, message, true, None)),
            None => Ok(()),
        };
    }
    let expected = args.value("expected").cloned().unwrap_or_default();
    // (What's tested: the input, or -ActualValue; the whole of it for the operators that take a collection, else
    // each item; none tests $null once, as Pester's do)
    let actuals: Vec<Value> = match (call.input, args.value("actual")) {
        (_, Some(actual)) if WHOLE.contains(&op.as_str()) => vec![Value::list(actual.clone().into_items_keeping_null())],
        (_, Some(actual)) => vec![actual.clone()],
        (Some(items), None) if items.is_empty() => vec![Value::Null],
        (Some(items), None) if WHOLE.contains(&op.as_str()) => vec![Value::list(items)],
        (Some(items), None) => items,
        (None, None) => vec![Value::Null],
    };
    for actual in actuals {
        if let Some(message) = check(shell, &op, &actual, &expected, negate, &because, &args)? {
            return Err(stop(shell, message, true, None));
        }
    }
    Ok(())
}

trait KeepNull {
    fn into_items_keeping_null(self) -> Vec<Value>;
}

impl KeepNull for Value {
    /// `@($x)`: a list's items, else the value alone ($null too).
    fn into_items_keeping_null(self) -> Vec<Value> {
        match self {
            Value::List(items) => crate::value::owned(items).values,
            other => vec![other],
        }
    }
}

/// Pester's " because ...," (nothing when there's no reason).
fn because(value: Option<&Value>) -> String {
    let text = value.map(Value::to_text).unwrap_or_default();
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    let lower = text.to_lowercase();
    let text = if lower.starts_with("because") && text[7..].starts_with(char::is_whitespace) { text[7..].trim_start() } else { text };
    format!(" because {text},")
}

/// The failure's message when `actual` doesn't pass the operator.
fn check(shell: &mut Shell, op: &str, actual: &Value, expected: &Value, negate: bool, because: &str, args: &Args) -> Res<Option<String>> {
    let e = || nicely(expected);
    let a = || nicely(actual);
    Ok(match op {
        "be" | "beexactly" => {
            let exact = op == "beexactly";
            let same = arrays_equal(actual, expected, exact);
            match (same, negate) {
                (true, false) | (false, true) => None,
                (false, false) => Some(be_message(actual, expected, exact, because)),
                (true, true) if exact => Some(format!("Expected {} to be different from the actual value,{because} but got exactly the same value.", e())),
                (true, true) => Some(format!("Expected {} to be different from the actual value,{because} but got the same value.", e())),
            }
        }
        "match" | "matchexactly" => {
            let ignore = if op == "match" { "(?i)" } else { "" };
            let regex = crate::builtins::regex(&format!("{ignore}{}", expected.to_text())).map_err(Flow::Error)?;
            let found = regex.is_match(&actual.to_text()).map_err(|e| Flow::Error(e.to_string()))?;
            let how = if op == "match" { "" } else { "case sensitively " };
            match (found, negate) {
                (true, false) | (false, true) => None,
                (false, false) => Some(format!("Expected regular expression {} to {how}match {},{because} but it did not match.", e(), a())),
                (true, true) => Some(format!("Expected regular expression {} to not {how}match {},{because} but it did match.", e(), a())),
            }
        }
        "betrue" | "befalse" => {
            let wants = (op == "betrue") != negate;
            (truthy(actual) != wants).then(|| format!("Expected ${},{because} but got {}.", if wants { "true" } else { "false" }, a()))
        }
        "begreaterthan" | "belessthan" | "begreaterorequal" | "belessorequal" => {
            // (-Not -BeGreaterThan is -BeLessOrEqual, and so on, as Pester's are)
            let op = match (op, negate) {
                ("begreaterthan", true) => "belessorequal",
                ("belessthan", true) => "begreaterorequal",
                ("begreaterorequal", true) => "belessthan",
                ("belessorequal", true) => "begreaterthan",
                (op, false) => op,
                _ => unreachable!("one of four"),
            };
            let (fails_when, said) = match op {
                "begreaterthan" => (BinOp::LeI, "greater than"),
                "belessthan" => (BinOp::GeI, "less than"),
                "begreaterorequal" => (BinOp::LtI, "greater than or equal to"),
                _ => (BinOp::GtI, "less than or equal to"),
            };
            let fails = shell.binary(actual.clone(), fails_when, expected.clone())?.truthy();
            fails.then(|| format!("Expected the actual value to be {said} {},{because} but got {}.", e(), a()))
        }
        "contain" | "bein" => {
            let (collection, item) = if op == "contain" { (actual, expected) } else { (expected, actual) };
            let found = collection.clone().into_items_keeping_null().iter().any(|i| crate::value::equals_as_operator(&fold_case(i.clone()), &fold_case(item.clone())));
            match (found, negate, op) {
                (true, false, _) | (false, true, _) => None,
                (false, false, "contain") => Some(format!("Expected {} to be found in collection {},{because} but it was not found.", e(), a())),
                (true, true, "contain") => Some(format!("Expected {} to not be found in collection {},{because} but it was found.", e(), a())),
                (false, false, _) => Some(format!("Expected collection {} to contain {},{because} but it was not found.", e(), a())),
                (true, true, _) => Some(format!("Expected collection {} to not contain {},{because} but it was found.", e(), a())),
            }
        }
        "belike" | "belikeexactly" => {
            let found = crate::glob::matches(&expected.to_text(), &actual.to_text(), op == "belike");
            let how = if op == "belike" { "like wildcard" } else { "case sensitive like wildcard" };
            match (found, negate) {
                (true, false) | (false, true) => None,
                (false, false) => Some(format!("Expected {how} {} to match {},{because} but it did not match.", e(), a())),
                (true, true) => Some(format!("Expected {how} {} to not match {},{because} but it did match.", e(), a())),
            }
        }
        "benullorempty" => {
            let (empty, shown) = null_or_empty(actual);
            match (empty, negate) {
                (true, false) | (false, true) => None,
                (false, false) => Some(format!("Expected $null or empty,{because} but got {}.", nicely(&shown))),
                (true, true) => Some(format!("Expected a value,{because} but got $null or empty.")),
            }
        }
        "havecount" => {
            let Some(wanted) = expected.as_int().filter(|n| *n >= 0) else {
                return Err(stop(shell, "Expected collection size must be greater than or equal to 0.".into(), true, Some("ArgumentException")));
            };
            let count = match actual {
                Value::Null => 0,
                other => other.field("count").and_then(|c| c.as_int()).unwrap_or(1),
            };
            let empty = wanted == 0;
            match (count == wanted, negate) {
                (true, false) | (false, true) => None,
                (false, false) => {
                    let expect = if empty { "Expected an empty collection".to_string() } else { format!("Expected a collection with size {wanted}") };
                    let but = if count != 0 { format!("but got collection with size {count} {}.", a()) } else { "but got an empty collection.".into() };
                    Some(format!("{expect},{because} {but}"))
                }
                (true, true) => {
                    let expect = if empty { "Expected a non-empty collection".to_string() } else { format!("Expected a collection with size different from {wanted}") };
                    let but = if count != 0 { format!("but got collection with that size {}.", a()) } else { "but got an empty collection.".into() };
                    Some(format!("{expect},{because} {but}"))
                }
            }
        }
        "exist" => {
            let text = actual.to_text();
            let found = !text.is_empty() && shell.path(&text).exists();
            match (found, negate) {
                (true, false) | (false, true) => None,
                (false, false) => Some(format!("Expected path {} to exist,{because} but it did not exist.", a())),
                (true, true) => Some(format!("Expected path {} to not exist,{because} but it did exist.", a())),
            }
        }
        "beoftype" => {
            let ty = expected.to_text();
            let ty = ty.trim_start_matches('[').trim_end_matches(']').to_string();
            let mut out = Out::Capture(Vec::new());
            shell.run_named("is-type", vec![actual.clone(), Value::Str(ty.clone())], vec![false, false], None, &mut out)?;
            let Out::Capture(found) = out else { unreachable!("captured") };
            let is = found.first().is_some_and(Value::truthy);
            let have = if negate { "not have" } else { "have" };
            (is == negate).then(|| format!("Expected the value to {have} type [{ty}] or any of its subtypes,{because} but got {} with type [{}].", a(), type_of(actual)))
        }
        "throw" => throw(shell, actual, negate, because, args)?,
        _ => None,
    })
}

/// Should -Throw: runs the block, which must stop with an error (whose message is like -ExpectedMessage).
fn throw(shell: &mut Shell, actual: &Value, negate: bool, because: &str, args: &Args) -> Res<Option<String>> {
    let thrown = match actual {
        given @ (Value::Block(_) | Value::Map(_)) if super::block_of(given).is_some() => {
            let block = super::block_of(given).expect("a block");
            shell.push_scope();
            let result = shell.as_try(|shell| shell.run_block(&block, &mut Out::Discard));
            shell.pop_scope();
            result
        }
        // (A block with a param block is a function, named by its value)
        Value::Str(name) if shell.function(name).is_some() => shell.as_try(|shell| shell.run_named(name, Vec::new(), Vec::new(), None, &mut Out::Discard)),
        _ => {
            let message = "Input is missing or not a ScriptBlock. Input to '-Throw' and '-Not -Throw' must be enclosed in curly braces.";
            return Err(stop(shell, message.into(), true, Some("ArgumentException")));
        }
    };
    let thrown = match thrown {
        Ok(()) | Err(Flow::Return(_)) => None,
        Err(Flow::Error(message) | Flow::Fail(message)) => {
            // (An error Should raised in the block is the block's, not the test's)
            super::with_runner(shell, |r| r.failure = None);
            Some(message)
        }
        Err(other) => return Err(other),
    };
    if negate {
        return Ok(thrown.map(|m| format!("Expected no exception to be thrown,{because} but an exception \"{m}\" was thrown.")));
    }
    let wanted = args.text("message").filter(|m| !m.trim().is_empty());
    let mut buts = Vec::new();
    if let (Some(wanted), Some(message)) = (&wanted, &thrown)
        && !crate::glob::matches(wanted, message, true)
    {
        buts.push(format!("the message was {}", nicely(&Value::Str(message.clone()))));
    }
    if thrown.is_none() {
        buts.push("no exception was thrown".to_string());
    }
    if buts.is_empty() {
        return Ok(None);
    }
    let filter = wanted.map(|w| format!(" with message like {}", nicely(&Value::Str(w)))).unwrap_or_default();
    Ok(Some(format!("Expected an exception{filter} to be thrown,{because} but {}.", buts.join(" and "))))
}

/// Pester's ArraysAreEqual: both null or empty, or the same items (lists inside compared as lists), compared as
/// `-eq` compares them (or `-ceq`).
pub(crate) fn arrays_equal(first: &Value, second: &Value, exact: bool) -> bool {
    // (A list holding itself, met again, is taken as equal there, so the comparison ends)
    let (Some(_first), Some(_second)) = (crate::value::walk_into("pester-first", first), crate::value::walk_into("pester-second", second)) else { return true };
    let first = first.clone().into_items_keeping_null();
    let second = second.clone().into_items_keeping_null();
    let empty = |items: &[Value]| items.is_empty() || (items.len() == 1 && matches!(items[0], Value::Null));
    if empty(&first) || empty(&second) {
        return empty(&first) && empty(&second);
    }
    first.len() == second.len() && first.iter().zip(&second).all(|(a, b)| same(a, b, exact))
}

fn same(a: &Value, b: &Value, exact: bool) -> bool {
    if matches!(a, Value::List(_)) || matches!(b, Value::List(_)) {
        return arrays_equal(a, b, exact);
    }
    // (As -eq compares: a hashtable or object only with itself)
    if exact { crate::value::equals_as_operator(b, a) } else { crate::value::equals_as_operator(&fold_case(b.clone()), &fold_case(a.clone())) }
}

/// The index where two collections first differ.
fn difference(actual: &[Value], expected: &[Value], exact: bool) -> Option<usize> {
    (0..expected.len()).find(|&i| !same(actual.get(i).unwrap_or(&Value::Null), &expected[i], exact))
}

/// `$($x)`: one item's list as the item.
fn unrolled(value: &Value) -> Value {
    match value {
        Value::List(items) if items.borrow().len() == 1 => items.borrow()[0].clone(),
        Value::List(items) if items.borrow().is_empty() => Value::Null,
        other => other.clone(),
    }
}

/// Should -Be's (and -BeExactly's) message: the collections' lengths or where they differ, or the strings' first
/// difference, or the values.
fn be_message(actual: &Value, expected: &Value, exact: bool, because: &str) -> String {
    // (A hashtable expected is a collection of itself to Pester, which compares it as one: a hashtable as an item)
    if let Value::Map(map) = expected
        && map.borrow().1.is_table()
        && map.borrow().get("ToString").is_none()
    {
        let shown = |v: &Value| match v {
            Value::Map(m) if m.borrow().1.is_table() => format!("@({})", nicely(v)),
            other => nicely(other),
        };
        let length = match actual {
            Value::List(items) => items.borrow().len(),
            _ => 1,
        };
        if length != 1 {
            return format!("Expected a collection @({}) with length 1,{because} but got a collection {} with length {length}.", nicely(expected), shown(actual));
        }
        return format!(
            "Expected collections to be the same,{because} but they were different.\nCollection lengths are both 1.\nCollections differ at index 0.\nExpected: @({})\nBut was:  {}",
            nicely(expected),
            shown(actual)
        );
    }
    if let (Value::List(a), Value::List(e)) = (actual, expected) {
        if a.borrow().len() != e.borrow().len() && !exact {
            return format!(
                "Expected a collection {} with length {},{because} but got a collection {} with length {}.",
                nicely(expected),
                e.borrow().len(),
                nicely(actual),
                a.borrow().len()
            );
        }
        if a.borrow().len() == e.borrow().len()
            && let Some(at) = difference(&a.borrow(), &e.borrow(), exact)
        {
            return format!(
                "Expected collections to be the same,{because} but they were different.\nCollection lengths are both {}.\nCollections differ at index {at}.\nExpected: {}\nBut was:  {}",
                e.borrow().len(),
                nicely(expected),
                nicely(actual)
            );
        }
    }
    let (actual, expected) = (unrolled(actual), unrolled(expected));
    let (Value::Str(a), Value::Str(e)) = (&actual, &expected) else {
        let exactly = if exact { "exactly " } else { "" };
        return format!("Expected {exactly}{},{because} but got {}.", nicely(&expected), nicely(&actual));
    };
    strings_message(a, e, exact, because)
}

fn strings_message(actual: &str, expected: &str, exact: bool, because: &str) -> String {
    let (a, e): (Vec<char>, Vec<char>) = (actual.chars().collect(), expected.chars().collect());
    let differs = |x: Option<&char>, y: Option<&char>| match (x, y) {
        (Some(x), Some(y)) if exact => x != y,
        (Some(x), Some(y)) => x.to_lowercase().ne(y.to_lowercase()),
        (None, None) => false,
        _ => true,
    };
    let at = (0..a.len().max(e.len())).find(|&i| differs(e.get(i), a.get(i))).unwrap_or(0);
    let mut lines = vec![format!("Expected strings to be the same,{because} but they were different.")];
    if a.len() != e.len() {
        lines.push(format!("Expected length: {}", e.len()));
        lines.push(format!("Actual length:   {}", a.len()));
    } else {
        lines.push(format!("String lengths are both {}.", e.len()));
    }
    lines.push(format!("Strings differ at index {at}."));
    lines.push(format!("Expected: '{}'", visible(expected)));
    lines.push(format!("But was:  '{}'", visible(actual)));
    lines.push(format!("{}{}^", " ".repeat(11), "-".repeat(at)));
    lines.join("\n")
}

/// Control characters as the symbols standing for them (a line end as ␊), as Pester shows strings that differ.
fn visible(text: &str) -> String {
    text.chars()
        .map(|c| match c as u32 {
            n @ 0..=0x1f => char::from_u32(0x2400 + n).unwrap_or(c),
            0x7f => '\u{2421}',
            _ => c,
        })
        .collect()
}

/// PowerShell's truth: a list of one is its item's.
fn truthy(value: &Value) -> bool {
    let Some(_walking) = crate::value::walk_into("pester-truthy", value) else { return true };
    match value {
        Value::List(items) if items.borrow().len() == 1 => truthy(&items.borrow()[0]),
        other => other.truthy(),
    }
}

/// Pester's -BeNullOrEmpty: null, nothing, one empty text (or empty hashtable or null); and what its message shows.
fn null_or_empty(actual: &Value) -> (bool, Value) {
    match actual {
        Value::Null => (true, Value::Null),
        Value::List(items) if items.borrow().is_empty() => (true, actual.clone()),
        Value::List(items) if items.borrow().len() == 1 => (one_empty(&items.borrow()[0]), items.borrow()[0].clone()),
        Value::List(_) => (false, actual.clone()),
        Value::Map(map) if map.borrow().1.is_table() => (map.borrow().0.is_empty(), actual.clone()),
        other => (one_empty(other), other.clone()),
    }
}

fn one_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Str(s) => s.is_empty(),
        Value::Map(map) if map.borrow().1.is_table() => map.borrow().0.is_empty(),
        Value::List(items) => items.borrow().is_empty(),
        _ => false,
    }
}

/// The type PowerShell would name a value's.
fn type_of(value: &Value) -> String {
    let name = match value {
        Value::Null => "<none>",
        Value::Str(_) => "string",
        Value::Int(n) if i32::try_from(*n).is_ok() => "int",
        Value::Int(_) => "long",
        Value::Float(_) => "double",
        Value::Bool(_) => "bool",
        Value::List(items) => return items.borrow().type_name().to_string(),
        Value::Map(map) if map.borrow().1 == MapKind::Table => "hashtable",
        Value::Map(map) if map.borrow().1 == MapKind::Ordered => "System.Collections.Specialized.OrderedDictionary",
        Value::Map(_) => "System.Management.Automation.PSCustomObject",
        Value::File(f) if f.kind == crate::value::FileKind::Dir => "System.IO.DirectoryInfo",
        Value::File(_) => "System.IO.FileInfo",
        Value::Block(_) => "scriptblock",
        Value::Date(_) => "datetime",
        Value::Span(_) => "timespan",
        Value::Version(_) => "version",
    };
    name.to_string()
}

/// A value as Pester's messages show it (its Format-Nicely): $null, $true, 'text', <empty>, numbers, {blocks},
/// @(lists).
pub(crate) fn nicely(value: &Value) -> String {
    let Some(_walking) = crate::value::walk_into("nicely", value) else { return "@(...)".into() };
    let was = crate::value::set_powershell_text(true);
    let text = match value {
        Value::Null => "$null".to_string(),
        Value::Bool(b) => format!("${b}"),
        Value::Str(s) if s.is_empty() => "<empty>".to_string(),
        Value::Str(s) => format!("'{s}'"),
        Value::Date(d) => d.format("o"),
        Value::Block(b) => format!("{{{}}}", b.source),
        Value::Map(map) if map.borrow().1.is_table() => map.borrow().1.type_name().to_string(),
        Value::Map(map) => format!("@{{{}}}", map.borrow().0.iter().map(|(k, v)| format!("{k}={}", v.to_text())).collect::<Vec<_>>().join("; ")),
        // (A list of one value shows as the value's text, as Pester's Is-Value takes it)
        Value::List(items) if items.borrow().len() == 1 && !matches!(items.borrow()[0], Value::List(_) | Value::Map(_) | Value::Null) => items.borrow()[0].to_text(),
        Value::List(items) => {
            let shown: Vec<String> = items.borrow().iter().take(10).map(nicely).collect();
            let more = if items.borrow().len() > 10 { format!(", ...{} more", items.borrow().len() - 10) } else { String::new() };
            format!("@({}{more})", shown.join(", "))
        }
        other => other.to_text(),
    };
    crate::value::set_powershell_text(was);
    text
}

#[cfg(test)]
#[path = "should_tests.rs"]
mod tests;
