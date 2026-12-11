//! Lists: where, each, sort, first, last, count, sum, and conversions between values.

use super::{Args, Call, failed, subjects};
use crate::shell::{Flow, Out, Res, Shell};
use crate::value::{Number, Value, compare, equals};
use std::cmp::Ordering;

fn block_arg(name: &str, args: &[Value]) -> Res<std::rc::Rc<crate::ast::Block>> {
    match args.first() {
        Some(Value::Block(block)) => Ok(block.clone()),
        _ => failed(name, "needs a block: { ... }"),
    }
}

pub fn where_(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let block = block_arg("where", &call.args)?;
    for item in call.input.unwrap_or_default() {
        let result = crate::shell::collapse(shell.run_with_it(&block, item.clone())?);
        if result.truthy() {
            shell.emit(out, item);
        }
    }
    Ok(())
}

/// `each [--begin {block}] [--end {block}] {block}`: runs the block for each input item as `$it`, with a block
/// before the first and after the last, as ForEach-Object -Begin and -End.
pub fn each(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("each", call.args, &call.bare, &["begin=", "end="])?;
    let block = block_arg("each", &args.rest)?;
    let phase = |key: &str| match args.value(key) {
        Some(Value::Block(b)) => Ok(Some(b.clone())),
        Some(_) => failed("each", format!("--{key} needs a block")),
        None => Ok(None),
    };
    let (begin, end) = (phase("begin")?, phase("end")?);
    if let Some(begin) = begin {
        shell.run_block_with_it(&begin, Value::Null, out)?;
    }
    for item in call.input.unwrap_or_default() {
        match shell.run_block_with_it(&block, item, out) {
            Err(Flow::Continue) => continue,
            Err(Flow::Break) => break,
            other => other?,
        }
    }
    if let Some(end) = end {
        shell.run_block_with_it(&end, Value::Null, out)?;
    }
    Ok(())
}

/// `entries [map]`: a map's entries as {Key, Name, Value}, as a hashtable's GetEnumerator() gives them.
pub fn entries(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in subjects(call.input, call.args) {
        let Value::Map(map) = value else {
            shell.emit(out, value);
            continue;
        };
        for (key, item) in crate::value::owned(map).0 {
            let mut entry = crate::value::Map::new();
            entry.insert("Key", Value::Str(key.clone()));
            entry.insert("Name", Value::Str(key));
            entry.insert("Value", item);
            shell.emit(out, Value::map(entry));
        }
    }
    Ok(())
}

/// `pick [--exclude names] [--index n...] fields`: each input item as a map of the fields named (a field is a name, or
/// a map of a Name and an Expression: a field's name or a block run with the item as `$it`), as Select-Object
/// -Property; --exclude leaves fields out; --index picks the items at those places instead.
pub fn pick(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("pick", call.args, &call.bare, &["exclude=", "index="])?;
    let items = without_nulls(call.input.unwrap_or_default());
    if let Some(index) = args.value("index") {
        let wanted: Vec<i64> = index.clone().into_items().iter().filter_map(Value::as_int).collect();
        for (i, item) in items.into_iter().enumerate() {
            if wanted.contains(&(i as i64)) {
                shell.emit(out, item);
            }
        }
        return Ok(());
    }
    let fields: Vec<Value> = args.rest.iter().cloned().flat_map(Value::into_items).collect();
    let exclude: Vec<String> = args.value("exclude").map(|v| v.clone().into_items().iter().map(|v| v.to_text().to_lowercase()).collect()).unwrap_or_default();
    for item in items {
        let mut map = crate::value::Map::new();
        let names: Vec<Value> = if fields.iter().any(|f| f.to_text() == "*") || fields.is_empty() {
            match &item {
                Value::Map(m) => m.borrow().keys().map(|k| Value::Str(k.clone())).collect(),
                _ => fields.clone(),
            }
        } else {
            fields.clone()
        };
        for field in names {
            match field {
                Value::Map(spec) => {
                    let spec = spec.borrow().clone();
                    let name = spec.get_loose("Name").or_else(|| spec.get_loose("Label")).or_else(|| spec.get_loose("n")).or_else(|| spec.get_loose("l")).map(Value::to_text).unwrap_or_default();
                    let value = match spec.get_loose("Expression").or_else(|| spec.get_loose("e")) {
                        Some(Value::Block(block)) => crate::shell::collapse(shell.run_with_it(block, item.clone())?),
                        Some(other) => item.field(&other.to_text()).unwrap_or(Value::Null),
                        None => Value::Null,
                    };
                    map.insert(name, value);
                }
                other => {
                    let name = other.to_text();
                    if exclude.contains(&name.to_lowercase()) {
                        continue;
                    }
                    map.insert(name.clone(), item.field(&name).unwrap_or(Value::Null));
                }
            }
        }
        shell.emit(out, Value::map(map));
    }
    Ok(())
}

/// Values in order, text ignoring case, then as written; in a translated PowerShell script, text in the culture's
/// order as Sort-Object sorts it, minding case only when `case_sensitive` (text the same but for case keeps its order).
fn order(a: &Value, b: &Value, case_sensitive: bool) -> Ordering {
    match (a, b) {
        (Value::Str(x), Value::Str(y)) if crate::value::powershell_text() => crate::value::culture_order(x, y, !case_sensitive),
        (Value::Str(x), Value::Str(y)) => x.to_lowercase().cmp(&y.to_lowercase()).then_with(|| x.cmp(y)),
        _ => compare(a, b).unwrap_or(Ordering::Equal),
    }
}

/// The value worked on: a field of each, or itself.
fn key(item: &Value, by: &Option<String>) -> Value {
    match by {
        Some(field) => item.field(field).unwrap_or(Value::Null),
        None => item.clone(),
    }
}

/// What `sort --by` sorts by: fields by name, blocks run with each item as `$it`, or maps of an Expression (a name
/// or block) and Descending, as Sort-Object takes them.
enum SortKey {
    Field(String),
    Block(std::rc::Rc<crate::ast::Block>),
}

fn sort_keys(by: Option<&Value>) -> Res<Vec<(SortKey, bool)>> {
    let Some(by) = by else { return Ok(Vec::new()) };
    let mut keys = Vec::new();
    for item in by.clone().into_items() {
        match item {
            Value::Block(block) => keys.push((SortKey::Block(block), false)),
            Value::Map(map) => {
                let map = map.borrow().clone();
                let descending = map.get_loose("Descending").is_some_and(Value::truthy) || map.get_loose("Ascending").is_some_and(|v| !v.truthy());
                match map.get_loose("Expression").or_else(|| map.get_loose("e")) {
                    Some(Value::Block(block)) => keys.push((SortKey::Block(block.clone()), descending)),
                    Some(other) => keys.push((SortKey::Field(other.to_text()), descending)),
                    None => return failed("sort", "a map to sort by needs its Expression"),
                }
            }
            other => keys.push((SortKey::Field(other.to_text()), false)),
        }
    }
    Ok(keys)
}

pub fn sort(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("sort", call.args, &call.bare, &["by|property=", "r|reverse|descending", "u|unique", "i|ignore-case", "case-sensitive", "ordinal", "keep-nulls"])?;
    let ordinal = args.has("ordinal");
    let case_sensitive = args.has("case-sensitive");
    let keys = sort_keys(args.value("by"))?;
    // (Sort-Object leaves a null out; a .NET list's Sort, which the translator sorts with --keep-nulls, keeps it)
    let items = subjects(call.input, args.rest.clone());
    let items = if args.has("keep-nulls") { items } else { without_nulls(items) };
    // (Each item's keys worked out once)
    let mut keyed = Vec::new();
    for item in items {
        let mut values = Vec::new();
        for (key, _) in &keys {
            values.push(match key {
                SortKey::Field(field) => item.field(field).unwrap_or(Value::Null),
                SortKey::Block(block) => crate::shell::collapse(shell.run_with_it(block, item.clone())?),
            });
        }
        if keys.is_empty() {
            values.push(item.clone());
        }
        keyed.push((values, item));
    }
    let descending: Vec<bool> = if keys.is_empty() { vec![false] } else { keys.iter().map(|(_, d)| *d).collect() };
    let reverse = args.has("reverse");
    keyed.sort_by(|(a, _), (b, _)| {
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            // (--ordinal: text by its characters' codes alone, as StringComparer.Ordinal)
            let order = if ordinal { x.to_text().cmp(&y.to_text()) } else { order(x, y, case_sensitive) };
            let order = if descending[i] != reverse { order.reverse() } else { order };
            if order != Ordering::Equal {
                return order;
            }
        }
        Ordering::Equal
    });
    if args.has("unique") {
        let ignore = args.has("ignore-case");
        let same = |a: &Vec<Value>, b: &Vec<Value>| {
            a.iter().zip(b).all(|(a, b)| if ignore { equals(&crate::shell::fold_case(a.clone()), &crate::shell::fold_case(b.clone())) } else { equals(a, b) })
        };
        if crate::value::powershell_text() {
            // (Sort-Object -Unique keeps the last of items it counts the same: 'b', 'B' gives B)
            let mut kept: Vec<(Vec<Value>, Value)> = Vec::new();
            for item in keyed {
                match kept.last_mut() {
                    Some(last) if same(&last.0, &item.0) => *last = item,
                    _ => kept.push(item),
                }
            }
            keyed = kept;
        } else {
            keyed.dedup_by(|(a, _), (b, _)| same(a, b));
        }
    }
    keyed.into_iter().for_each(|(_, item)| shell.emit(out, item));
    Ok(())
}

pub fn unique(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("unique", call.args, &call.bare, &["adjacent", "i|ignore-case", "as-string", "on-type"])?;
    let items = subjects(call.input, args.take_rest());
    // (Get-Unique keeps a null; Select-Object -Unique, as the rest of Select-Object, leaves it out)
    let items = if args.has("adjacent") { items } else { without_nulls(items) };
    if args.has("adjacent") {
        // (Get-Unique: an item the same as the one before it is left out, text minding case unless -i)
        let key = |item: &Value| -> Value {
            let item = if args.has("as-string") { Value::Str(item.to_text()) } else { item.clone() };
            if args.has("ignore-case") { crate::shell::fold_case(item) } else { item }
        };
        let mut before: Option<Value> = None;
        for item in items {
            let same = match &before {
                _ if matches!(item, Value::Null) => false,
                Some(b) if args.has("on-type") => b.type_name() == item.type_name(),
                Some(b) => equals(&key(b), &key(&item)),
                None => false,
            };
            before = Some(item.clone());
            if !same {
                shell.emit(out, item);
            }
        }
        return Ok(());
    }
    let mut seen: Vec<Value> = Vec::new();
    for item in items {
        if !seen.iter().any(|s| equals(s, &item)) {
            seen.push(item.clone());
            shell.emit(out, item);
        }
    }
    Ok(())
}

fn count_arg(name: &str, args: &[Value], default: i64) -> Res<usize> {
    match args.first() {
        None => Ok(default as usize),
        Some(value) => match value.as_int() {
            Some(n) if n >= 0 => Ok(n as usize),
            _ => failed(name, format!("needs how many, not '{}'", value.to_text())),
        },
    }
}

/// The input of `first`, `last` and `skip`, with how many they take: in a PowerShell script without its nulls, as
/// Select-Object leaves them out, unless `--keep-nulls` (the translator's own uses, for a .NET list's items).
fn counted_input(name: &str, call: Call) -> Res<(usize, Vec<Value>)> {
    let args = Args::parse(name, call.args, &call.bare, &["keep-nulls"])?;
    let n = count_arg(name, &args.rest, 1)?;
    let items = call.input.unwrap_or_default();
    Ok((n, if args.has("keep-nulls") { items } else { without_nulls(items) }))
}

pub fn first(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let (n, items) = counted_input("first", call)?;
    for item in items.into_iter().take(n) {
        shell.emit(out, item);
    }
    Ok(())
}

pub fn last(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let (n, items) = counted_input("last", call)?;
    let skip = items.len().saturating_sub(n);
    for item in items.into_iter().skip(skip) {
        shell.emit(out, item);
    }
    Ok(())
}

pub fn skip(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let (n, items) = counted_input("skip", call)?;
    for item in items.into_iter().skip(n) {
        shell.emit(out, item);
    }
    Ok(())
}

pub fn count(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let n = subjects(call.input, call.args).len();
    shell.emit(out, Value::Int(n as i64));
    Ok(())
}

/// The numbers of the input (or of a field of each item).
fn numbers(name: &str, call: Call) -> Res<Vec<Number>> {
    let mut args = Args::parse(name, call.args, &call.bare, &["by|property="])?;
    let by = args.text("by");
    let mut found = Vec::new();
    for item in subjects(call.input, args.take_rest()) {
        let value = key(&item, &by);
        match value.as_number() {
            Some(n) => found.push(n),
            None if matches!(value, Value::Null) => {}
            None => return failed(name, format!("'{}' isn't a number", value.to_text())),
        }
    }
    Ok(found)
}

pub fn sum(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut total = Number::Int(0);
    for n in numbers("sum", call)? {
        total = match (total, n) {
            (Number::Int(a), Number::Int(b)) => a.checked_add(b).map(Number::Int).unwrap_or(Number::Float(a as f64 + b as f64)),
            (a, b) => Number::Float(a.as_f64() + b.as_f64()),
        };
    }
    shell.emit(out, total.value());
    Ok(())
}

fn extreme(shell: &mut Shell, name: &str, call: Call, out: &mut Out, want: Ordering) -> Res<()> {
    let found = numbers(name, call)?.into_iter().reduce(|a, b| {
        if b.as_f64().partial_cmp(&a.as_f64()) == Some(want) { b } else { a }
    });
    shell.emit(out, found.map(Number::value).unwrap_or(Value::Null));
    Ok(())
}

pub fn min(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    extreme(shell, "min", call, out, Ordering::Less)
}

pub fn max(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    extreme(shell, "max", call, out, Ordering::Greater)
}

pub fn reverse(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut items = subjects(call.input, call.args);
    items.reverse();
    items.into_iter().for_each(|item| shell.emit(out, item));
    Ok(())
}

pub fn get(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let Some(field) = call.args.first().map(Value::to_text) else { return failed("get", "needs a field") };
    for item in call.input.unwrap_or_default() {
        match item.field(&field) {
            Some(value) => shell.emit(out, value),
            None => return failed("get", format!("a {} has no field '{field}'", item.type_name())),
        }
    }
    Ok(())
}

pub fn range(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("range", call.args, &call.bare, &["up", "down"])?;
    let rest = args.take_rest();
    let (Some(from), Some(to)) = (rest.first().and_then(Value::as_int), rest.get(1).and_then(Value::as_int)) else {
        return failed("range", "needs two whole numbers");
    };
    if args.has("up") && from > to || args.has("down") && from < to {
        return Ok(());
    }
    if to.abs_diff(from) > 10_000_000 {
        return failed("range", "can make at most 10000000 numbers");
    }
    let numbers: Box<dyn Iterator<Item = i64>> = if from <= to { Box::new(from..=to) } else { Box::new((to..=from).rev()) };
    for n in numbers {
        shell.emit(out, Value::Int(n));
    }
    Ok(())
}

/// The value a conversion works on: its argument, or the input.
fn one_value(name: &str, call: Call) -> Res<Vec<Value>> {
    match (call.args.into_iter().next(), call.input) {
        (Some(value), _) => Ok(vec![value]),
        (None, Some(items)) => Ok(items),
        (None, None) => failed(name, "needs a value"),
    }
}

/// The whole numbers a .NET type holds, by its short name, and how .NET names it when a value is out of them (the
/// largest a UInt64 holds past what a whole number here holds).
fn whole_range(name: &str) -> Option<(i64, i64, &'static str, &'static str)> {
    Some(match name.to_lowercase().as_str() {
        "byte" => (0, 255, "System.Byte", "an unsigned byte"),
        "sbyte" => (-128, 127, "System.SByte", "a signed byte"),
        "int16" => (i64::from(i16::MIN), i64::from(i16::MAX), "System.Int16", "an Int16"),
        "uint16" => (0, i64::from(u16::MAX), "System.UInt16", "a UInt16"),
        "int32" => (i64::from(i32::MIN), i64::from(i32::MAX), "System.Int32", "an Int32"),
        "uint32" => (0, i64::from(u32::MAX), "System.UInt32", "a UInt32"),
        "uint64" => (0, i64::MAX, "System.UInt64", "a UInt64"),
        "int64" => (i64::MIN, i64::MAX, "System.Int64", "an Int64"),
        _ => return None,
    })
}

/// `int [--of type] [value]`: a value as a whole number; with --of (byte, sbyte, int16, uint16, int32, uint32,
/// uint64 or int64), one that .NET type holds, as PowerShell's cast to it refuses one out of its range.
pub fn int(shell: &mut Shell, mut call: Call, out: &mut Out) -> Res<()> {
    let mut range = None;
    if call.args.len() >= 2 && call.bare.first() == Some(&true) && matches!(&call.args[0], Value::Str(s) if s == "--of") {
        let name = call.args[1].to_text();
        let Some(found) = whole_range(&name) else {
            return failed("int", format!("no whole number type '{name}' (byte, sbyte, int16, uint16, int32, uint32, uint64 or int64)"));
        };
        range = Some(found);
        call.args.drain(..2);
        call.bare.drain(..2.min(call.bare.len()));
    }
    let type_name = range.map_or("System.Int64", |(_, _, type_name, _)| type_name);
    let called = range.map_or("an Int64", |(_, _, _, called)| called);
    for value in one_value("int", call)? {
        let n = match &value {
            Value::Null => 0,
            Value::Str(s) if s.trim().is_empty() => 0,
            other => match other.as_number() {
                Some(Number::Int(n)) => n,
                // (Rounded half to even, as PowerShell's [int] is; one too large for a whole number fails, as there)
                Some(Number::Float(f)) => match round_even(f) {
                    r if (-9.223_372_036_854_776e18..9.223_372_036_854_776e18).contains(&r) => r as i64,
                    _ => return super::failed_cast("int", other, type_name, &format!("Value was either too large or too small for {called}."), format!("'{}' is too large for a whole number", other.to_text())),
                },
                None => return super::failed_cast("int", other, type_name, &format!("The input string '{}' was not in a correct format.", other.to_text()), format!("'{}' isn't a number", other.to_text())),
            },
        };
        if let Some((least, most, type_name, called)) = range
            && !(least..=most).contains(&n)
        {
            let reason = format!("Value was either too large or too small for {called}.");
            return super::failed_cast("int", &value, type_name, &reason, format!("Cannot convert value \"{}\" to type \"{type_name}\". Error: \"{reason}\"", value.to_text()));
        }
        shell.emit(out, Value::Int(n));
    }
    Ok(())
}

fn round_even(f: f64) -> f64 {
    let r = f.round();
    if (f - f.trunc()).abs() == 0.5 && r % 2.0 != 0.0 { r - f.signum() } else { r }
}

pub fn float(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in one_value("float", call)? {
        match value.as_number() {
            Some(n) => shell.emit(out, Value::Float(n.as_f64())),
            None if matches!(value, Value::Null) => shell.emit(out, Value::Float(0.0)),
            None => return super::failed_cast("float", &value, "System.Double", &format!("The input string '{}' was not in a correct format.", value.to_text()), format!("'{}' isn't a number", value.to_text())),
        }
    }
    Ok(())
}

pub fn str_(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in one_value("str", call)? {
        shell.emit(out, Value::Str(value.to_text()));
    }
    Ok(())
}

pub fn bool_(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    for value in one_value("bool", call)? {
        shell.emit(out, Value::Bool(value.truthy()));
    }
    Ok(())
}

pub fn round(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let (digits, values) = match (call.args.as_slice(), call.input) {
        ([digits], Some(items)) => (digits.as_int().unwrap_or(0), items),
        ([value], None) => (0, vec![value.clone()]),
        ([value, digits], None) => (digits.as_int().unwrap_or(0), vec![value.clone()]),
        ([], Some(items)) => (0, items),
        _ => return failed("round", "needs a number"),
    };
    for value in values {
        let Some(n) = value.as_number() else { return failed("round", format!("'{}' isn't a number", value.to_text())) };
        // (Formatted to the digits, which rounds the number as it really is: 2.675 is a little under, so 2.67)
        let value = if digits <= 0 {
            Value::Int(round_even(n.as_f64()) as i64)
        } else {
            let text = format!("{:.*}", digits.min(15) as usize, n.as_f64());
            Value::Float(text.parse().unwrap_or(n.as_f64()))
        };
        shell.emit(out, value);
    }
    Ok(())
}

pub fn math(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = call.args.into_iter();
    let Some(op) = args.next().map(|v| v.to_text()) else { return failed("math", "needs floor, ceiling, abs, min or max") };
    let values: Vec<Value> = match call.input {
        Some(items) if args.len() == 0 => items,
        _ => args.flat_map(Value::into_items).collect(),
    };
    let mut numbers = Vec::new();
    for value in &values {
        match value.as_number() {
            Some(n) => numbers.push(n),
            None => return failed("math", format!("'{}' isn't a number", value.to_text())),
        }
    }
    let whole = |f: f64| if f.fract() == 0.0 && f.abs() < 9e15 { Value::Int(f as i64) } else { Value::Float(f) };
    match op.as_str() {
        "floor" | "ceiling" | "abs" => {
            for n in numbers {
                let f = n.as_f64();
                shell.emit(out, whole(match op.as_str() {
                    "floor" => f.floor(),
                    "ceiling" => f.ceil(),
                    _ => f.abs(),
                }));
            }
        }
        "min" | "max" => {
            let pick = numbers.into_iter().map(Number::as_f64).reduce(|a, b| if (op == "min") == (b < a) { b } else { a });
            shell.emit(out, pick.map(whole).unwrap_or(Value::Null));
        }
        "sqrt" | "truncate" | "log" | "log10" | "exp" | "sign" | "round" => {
            for n in numbers {
                let f = n.as_f64();
                shell.emit(out, whole(match op.as_str() {
                    "sqrt" => f.sqrt(),
                    "truncate" => f.trunc(),
                    "log" => f.ln(),
                    "log10" => f.log10(),
                    "exp" => f.exp(),
                    // (Half to even, as [math]::Round and round are)
                    "round" => round_even(f),
                    _ => f.signum() * f64::from(u8::from(f != 0.0)),
                }));
            }
        }
        "pow" => {
            let [base, power] = numbers.as_slice() else { return failed("math", "pow needs a number and its power") };
            shell.emit(out, whole(base.as_f64().powf(power.as_f64())));
        }
        other => return failed("math", format!("no '{other}': floor, ceiling, abs, min, max, sqrt, pow, truncate, log, log10, exp or sign")),
    }
    Ok(())
}

pub fn measure(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("measure", call.args, &call.bare, &["by|property=", "sum", "average", "maximum", "minimum"])?;
    let by = args.text("by");
    let items = without_nulls(subjects(call.input, args.take_rest()));
    let mut map = crate::value::Map::new();
    map.insert("count", Value::Int(items.len() as i64));
    let numbers: Vec<f64> = items.iter().filter_map(|item| key(item, &by).as_number()).map(Number::as_f64).collect();
    let whole = |f: f64| if f.fract() == 0.0 && f.abs() < 9e15 { Value::Int(f as i64) } else { Value::Float(f) };
    // (2026-12-10: with statistics named, only those are given, as Measure-Object gives them, and a sum of nothing
    // is 0; in a PowerShell script none are given unless named, as Measure-Object gives only the count. Measure-Object
    // -Sum of nothing gave no sum, and Measure-Object alone a sum)
    let named = ["sum", "average", "maximum", "minimum"].iter().any(|n| args.has(n));
    let wanted = |name: &str| if named { args.has(name) } else { !crate::value::powershell_text() };
    if numbers.is_empty() {
        for name in ["sum", "average", "minimum", "maximum"] {
            map.insert(name, if name == "sum" && named && wanted(name) { Value::Int(0) } else { Value::Null });
        }
    } else {
        let sum: f64 = numbers.iter().sum();
        let stats = [
            ("sum", whole(sum)),
            ("average", whole(sum / numbers.len() as f64)),
            ("minimum", whole(numbers.iter().copied().fold(f64::INFINITY, f64::min))),
            ("maximum", whole(numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max))),
        ];
        for (name, value) in stats {
            map.insert(name, if wanted(name) { value } else { Value::Null });
        }
    }
    shell.emit(out, Value::map(map));
    Ok(())
}

/// The items without their nulls, in a PowerShell script: the cmdlets `measure`, `pick`, `group`, `unique`, `sort`,
/// `first`, `last` and `skip` are there (Measure-Object, Select-Object, Group-Object, Sort-Object) leave `$null` out. Proxy Terminal's own scripts keep them.
/// (2026-12-10: `@(1, $null, 2) | Measure-Object` counted 3)
pub(crate) fn without_nulls(items: Vec<Value>) -> Vec<Value> {
    if crate::value::powershell_text() { items.into_iter().filter(|v| !matches!(v, Value::Null)).collect() } else { items }
}

pub fn list(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    // (--of: a .NET collection's type, as a translated script's `[List[int]]::new()` makes one, which it's named by)
    if call.args.first().is_some_and(|a| matches!(a, Value::Str(s) if s == "--of")) && call.bare.first() == Some(&true) {
        let Some(kind) = call.args.get(1).map(Value::to_text) else { return failed("list", "--of needs a type") };
        let items = subjects(call.input, call.args[2..].to_vec());
        shell.emit(out, Value::collection(items, &kind));
        return Ok(());
    }
    let items = subjects(call.input, call.args);
    shell.emit(out, Value::list(items));
    Ok(())
}

pub fn ignore(_shell: &mut Shell, _call: Call, _out: &mut Out) -> Res<()> {
    Ok(())
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;
