//! The checks a PowerShell parameter is written with ([ValidateSet()], [ValidateRange()] and the like, and a mandatory
//! one given nothing), each failing with PowerShell's own message.

use super::{Args, Call, failed};
use crate::shell::{Flow, Out, Res, Shell};
use crate::value::{Value, float_text};

const EMPTY_ITEM: &str =
    "The argument is null, empty, or an element of the argument collection contains a null value. Supply a collection that does not contain any null values and then try the command again.";

/// `param-check name given value --set list ...`: fails when the parameter's value isn't one it takes. `given` is the
/// parameters given, by name (one left out isn't checked), or null when it was.
pub fn param_check(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let args = Args::parse(
        "param-check",
        call.args,
        &call.bare,
        &["mandatory=", "allow=", "set=", "case-sensitive", "range=", "length=", "count=", "pattern=", "source=", "script=", "not=", "message="],
    )?;
    let [name, given, value] = args.rest.as_slice() else { return failed("param-check", "needs a parameter's name, the parameters given and its value") };
    let name = name.to_text();
    if let Value::Map(given) = given
        && !given.borrow().0.iter().any(|(key, _)| key.to_lowercase() == name.to_lowercase())
    {
        return Ok(());
    }
    if let Some(of) = args.text("mandatory") {
        return match missing(value, &of, &args.text("allow").unwrap_or_default()) {
            Some(why) => Err(Flow::Error(format!("Cannot bind argument to parameter '{name}' because it is {why}."))),
            None => Ok(()),
        };
    }
    let Some(why) = refusal(shell, &args, value)? else { return Ok(()) };
    // (Its ErrorMessage, with the value and what it's checked against in it)
    let why = match args.text("message") {
        Some(message) if args.value("not").is_none() => message.replace("{0}", &why.value).replace("{1}", &why.against),
        _ => why.message,
    };
    Err(Flow::Error(format!("Cannot validate argument on parameter '{name}'. {why}")))
}

/// What a mandatory parameter was given that PowerShell doesn't bind to one.
fn missing(value: &Value, of: &str, allow: &str) -> Option<&'static str> {
    let allows = |what: &str| allow.split(' ').any(|a| a == what);
    let item = |value: &Value, text: bool| match value {
        Value::Null if !allows("null") => Some("null"),
        Value::Str(s) if text && s.is_empty() && !allows("emptystring") => Some("an empty string"),
        _ => None,
    };
    match value {
        Value::List(items) if of != "value" => {
            let items = items.borrow();
            if items.is_empty() {
                return (!allows("emptycollection")).then_some("an empty array");
            }
            items.iter().find_map(|i| item(i, of == "texts"))
        }
        other => item(other, of == "text" || of == "texts"),
    }
}

/// Why a value is refused, with the value and what it was checked against as text.
struct Refusal {
    message: String,
    value: String,
    against: String,
}

fn refusal(shell: &mut Shell, args: &Args, value: &Value) -> Res<Option<Refusal>> {
    let refuse = |message: String, value: String, against: String| Ok(Some(Refusal { message, value, against }));
    let list = |key: &str| args.value(key).map(|v| v.clone().into_items());
    if let Some(not) = args.text("not") {
        let blank = |v: &Value| match v {
            Value::Null => true,
            Value::Str(s) => (not == "empty" && s.is_empty()) || (not == "blank" && s.trim().is_empty()),
            _ => false,
        };
        let message = match value {
            Value::List(items) if (items.borrow().is_empty() && not != "null") || items.borrow().iter().any(blank) => EMPTY_ITEM,
            Value::List(_) => return Ok(None),
            other if !blank(other) => return Ok(None),
            _ if not == "null" => "The argument is null. Provide a valid value for the argument, and then try running the command again.",
            _ if not == "blank" => "The argument is null, empty, or consists of only white-space characters. Provide an argument that contains non white-space characters, and then try the command again.",
            _ => "The argument is null or empty. Provide an argument that is not null or empty, and then try the command again.",
        };
        return refuse(message.into(), String::new(), String::new());
    }
    if let Some(bounds) = list("count") {
        let [least, most] = bounds.as_slice() else { return failed("param-check", "--count needs the least and the most") };
        let (least, most) = (least.as_int().unwrap_or(0), most.as_int().unwrap_or(i64::MAX));
        let count = if let Value::List(items) = value { items.borrow().len() as i64 } else { i64::from(!matches!(value, Value::Null)) };
        if (least..=most).contains(&count) {
            return Ok(None);
        }
        let message = format!("The parameter requires at least {least} value(s) and no more than {most} value(s) - {count} value(s) were provided.");
        return refuse(message, count.to_string(), format!("{least},{most}"));
    }
    // (The others check each of a list's items)
    let items = match value {
        Value::List(items) => items.borrow().to_vec(),
        other => vec![other.clone()],
    };
    for item in items {
        let text = item.to_text();
        if matches!(item, Value::Null) {
            return refuse(EMPTY_ITEM.into(), text, String::new());
        }
        if let Some(set) = list("set") {
            let set: Vec<String> = set.iter().map(Value::to_text).collect();
            let same = |a: &str| if args.has("case-sensitive") { a == text } else { a.to_lowercase() == text.to_lowercase() };
            if !set.iter().any(|a| same(a)) {
                let set = set.join(",");
                let message = format!("The argument \"{text}\" does not belong to the set \"{set}\" specified by the ValidateSet attribute. Supply an argument that is in the set and then try the command again.");
                return refuse(message, text, set);
            }
        }
        if let Some(range) = list("range")
            && let Some((message, against)) = out_of_range(&item, &text, &range)?
        {
            return refuse(message, text, against);
        }
        if let Some(bounds) = list("length") {
            let [least, most] = bounds.as_slice() else { return failed("param-check", "--length needs the least and the most") };
            let (least, most) = (least.as_int().unwrap_or(0), most.as_int().unwrap_or(i64::MAX));
            if !matches!(item, Value::Str(_)) {
                return refuse("The ValidateLength attribute cannot be applied to a parameter that is not a string or string[] parameter. Make the parameter a string or string[] parameter.".into(), text, String::new());
            }
            // (As .NET counts a string's characters)
            let length = text.encode_utf16().count() as i64;
            let (size, than, bound) = if length < least { ("short", "greater", least) } else { ("long", "shorter", most) };
            if !(least..=most).contains(&length) {
                let message = format!("The character length ({length}) of the argument is too {size}. Specify an argument with a length that is {than} than or equal to \"{bound}\", and then try the command again.");
                return refuse(message, text, format!("{least},{most}"));
            }
        }
        if let Some(pattern) = args.text("pattern") {
            let written = if args.has("case-sensitive") { pattern.clone() } else { format!("(?i){pattern}") };
            let regex = super::regex_as(&pattern, &written).map_err(Flow::Error)?;
            if !regex.is_match(&text).map_err(|e| Flow::Error(e.to_string()))? {
                return refuse(format!("The argument \"{text}\" does not match the \"{pattern}\" pattern. Supply an argument that matches \"{pattern}\" and try the command again."), text, pattern);
            }
        }
        if let Some(Value::Block(block)) = args.value("script") {
            let source = args.text("source").unwrap_or_default();
            // (What it throws says why)
            let held = match shell.as_try(|shell| shell.run_with_it(block, item.clone())) {
                Ok(values) => crate::shell::collapse(values).truthy(),
                Err(Flow::Error(why) | Flow::Fail(why)) => return refuse(why, text, source),
                Err(other) => return Err(other),
            };
            if !held {
                let message = format!("The \"{source}\" validation script for the argument with value \"{text}\" did not return a result of True. Determine why the validation script failed, and then try the command again.");
                return refuse(message, text, source);
            }
        }
    }
    Ok(None)
}

/// Why a number isn't in a range, `[least, most]` or a kind of number (`Positive`), and the range as text.
fn out_of_range(item: &Value, text: &str, range: &[Value]) -> Res<Option<(String, String)>> {
    let not_a_number = || {
        format!("The argument cannot be validated because its type \"{}\" is not the same type (Int32) as the maximum and minimum limits of the parameter. Make sure the argument is of type Int32 and then try the command again.", if matches!(item, Value::Str(_)) { "String" } else { item.type_name() })
    };
    let kind = |range: &[Value]| if let [Value::Str(kind)] = range { Some(kind.to_lowercase()) } else { None };
    let number = item.as_number().map(|n| n.as_f64());
    if let Some(kind) = kind(range) {
        let Some(n) = number else { return Ok(Some((not_a_number(), kind))) };
        let (holds, than) = match kind.as_str() {
            "positive" => (n > 0.0, "greater than zero"),
            "negative" => (n < 0.0, "less than zero"),
            "nonnegative" => (n >= 0.0, "greater than or equal to zero"),
            "nonpositive" => (n <= 0.0, "less than or equal to zero"),
            _ => return failed("param-check", format!("no range '{kind}'")),
        };
        return Ok((!holds).then(|| (format!("The argument \"{text}\" cannot be validated because its value is not {than}."), kind)));
    }
    let [least, most] = range else { return failed("param-check", "--range needs the least and the most") };
    let against = format!("{},{}", least.to_text(), most.to_text());
    // (Limits that aren't numbers, dates say, are compared as the language compares them)
    let (below, above) = match (number, least.as_number().map(|n| n.as_f64()), most.as_number().map(|n| n.as_f64())) {
        (Some(n), Some(least), Some(most)) => (n < least, n > most),
        (None, Some(_), Some(_)) => return Ok(Some((not_a_number(), against))),
        _ => (crate::value::compare(item, least) == Some(std::cmp::Ordering::Less), crate::value::compare(item, most) == Some(std::cmp::Ordering::Greater)),
    };
    let text = number.map_or_else(|| text.to_string(), float_text);
    Ok(if below {
        Some((format!("The {text} argument is less than the minimum allowed range of {0}. Supply an argument that is greater than or equal to {0} and then try the command again.", least.to_text()), against))
    } else if above {
        Some((format!("The {text} argument is greater than the maximum allowed range of {0}. Supply an argument that is less than or equal to {0} and then try the command again.", most.to_text()), against))
    } else {
        None
    })
}
