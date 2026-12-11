//! The tests of what the commands share: flags, usage, regular expressions.

use super::*;

fn s(text: &str) -> Value {
    Value::Str(text.into())
}

#[test]
fn flags_short_long_combined_and_with_values() {
    let args = Args::parse("ls", vec![s("-la"), s("--depth=2"), s("src"), s("--filter"), s("*.rs"), s("-5")], &[], &["l|long", "a|all", "depth=", "filter="]).unwrap();
    assert!(args.has("long") && args.has("all"));
    let colored = Args::parse("print", vec![s("-c"), s("red")], &[], &["c|color|foregroundcolor="]).unwrap();
    assert_eq!(colored.text("color").unwrap(), "red");
    assert_eq!(args.number("ls", "depth").unwrap(), Some(2));
    assert_eq!(args.text("filter").unwrap(), "*.rs");
    assert_eq!(args.rest, vec![s("src"), s("-5")]);
}

#[test]
fn an_unknown_flag_fails_and_double_dash_ends_them() {
    assert!(matches!(Args::parse("rm", vec![s("-x")], &[], &["r|recurse"]), Err(Flow::Fail(m)) if m.contains("no flag -x")));
    let args = Args::parse("rm", vec![s("--"), s("-x")], &[], &["r|recurse"]).unwrap();
    assert_eq!(args.rest, vec![s("-x")]);
    // (Text quoted or from a variable is never a flag)
    let args = Args::parse("print", vec![s("-- done"), s("-c")], &[false, false], &["c|color="]).unwrap();
    assert_eq!(args.rest, vec![s("-- done"), s("-c")]);
}

#[test]
fn a_short_flag_taking_a_value_needs_one_attached_or_after_it() {
    let args = Args::parse("print", vec![s("-cred"), s("x")], &[], &["c|color="]).unwrap();
    assert_eq!((args.text("color").unwrap(), args.rest), ("red".to_string(), vec![s("x")]));
    assert!(matches!(Args::parse("print", vec![s("-c")], &[], &["c|color="]), Err(Flow::Fail(m)) if m == "print: -c needs a value"));
    assert!(matches!(Args::parse("ls", vec![s("--depth")], &[], &["depth="]), Err(Flow::Fail(m)) if m == "ls: --depth needs a value"));
    // (--flag=false turns a switch off, and a value that isn't a number says so)
    let args = Args::parse("ls", vec![s("--long=false"), s("--all=yes"), s("--depth=x")], &[], &["l|long", "a|all", "depth="]).unwrap();
    assert!(!args.has("long") && args.has("all"));
    assert!(matches!(args.number("ls", "depth"), Err(Flow::Fail(m)) if m == "ls: --depth needs a number, not 'x'"));
    assert_eq!(Args::parse("x", vec![s("-"), Value::Int(-1)], &[], &[]).unwrap().rest, vec![s("-"), Value::Int(-1)]);
}

#[test]
fn a_flag_taking_many_keeps_each_value_given_and_others_the_last() {
    let args = Args::parse("fetch", vec![s("-H"), s("A: 1"), s("--header=B: 2"), s("-HC: 3"), s("-o"), s("x"), s("-o"), s("y")], &[], &["H|header=*", "o|out="]).unwrap();
    assert_eq!(args.value("header").unwrap(), &Value::list(vec![s("A: 1"), s("B: 2"), s("C: 3")]));
    assert_eq!(args.text("out").unwrap(), "y");
}

#[test]
fn leading_flags_end_at_the_first_word_that_isnt_one() {
    let args = Args::parse_leading("start", vec![s("--wait"), s("git"), s("--version"), s("-x")], &[], &["w|wait"]).unwrap();
    assert!(args.has("wait"));
    assert_eq!(args.rest, vec![s("git"), s("--version"), s("-x")]);
    let args = Args::parse_leading("start", vec![Value::Int(1), s("--wait")], &[], &["w|wait"]).unwrap();
    assert_eq!((args.has("wait"), args.rest.len()), (false, 2));
    let args = Args::parse_leading("start", vec![s("quoted"), s("--wait")], &[false, true], &["w|wait"]).unwrap();
    assert_eq!((args.has("wait"), args.rest.len()), (false, 2));
}

#[test]
fn every_command_says_how_to_use_it_with_help() {
    for command in all() {
        if matches!(command.name, "echo" | "run") {
            continue;
        }
        let (out, err, code) = crate::testing::run(&crate::testing::temp_dir("help"), &format!("{} --help", command.name));
        assert_eq!((out, err, code), (format!("{}\n  {}\n", command.usage, command.about), String::new(), 0), "{}", command.name);
    }
    // (echo outputs --help, and run gives it to what it runs)
    assert_eq!(crate::testing::run(&crate::testing::temp_dir("help"), "echo --help; run echo --help").0, "--help\n--help\n");
}

#[test]
fn every_command_with_flags_fails_at_one_it_doesnt_know() {
    let with_flags = [
        "basename", "base64", "bytes", "cat", "clip", "contains", "cp", "date", "date-add", "date-set", "each", "env-var", "eprint", "exists", "fetch",
        "dirname", "from-csv", "full-path", "group", "guid", "hash", "index-of", "join-path", "kill", "like", "link", "ls", "match-lines", "measure", "max", "min", "mkdir", "mv",
        "out-string", "pick", "ports", "print", "proc-affinity", "proc-output", "ps", "ps-modules", "random", "range", "read-line", "regex-match", "registry", "replace",
        "rm", "save", "sort", "span", "split", "start", "starts-with", "ends-with", "sum", "tempdir", "tempfile", "to-csv", "to-json", "touch", "transcript",
        "type-name", "var-add-unique", "var-remove", "wait-pid", "win-events",
    ];
    for name in with_flags {
        let (_, err, code) = crate::testing::run(&crate::testing::temp_dir("flags"), &format!("[1] | {name} --zz-not-a-flag"));
        assert_eq!((err, code), (format!("{name}: no flag --zz-not-a-flag (see {name} --help)\n"), 1), "{name}");
    }
}

#[test]
fn commands_are_found_by_name() {
    assert!(find("ls").is_some());
    assert_eq!(usage("pwd").unwrap(), "pwd [--ps]\n  The folder (--ps as PowerShell's PathInfo, its Path shown as a table)\n");
    assert!(usage("nothing").is_none());
}

#[test]
fn colors_are_taken_out_of_text() {
    assert_eq!(strip_colors("\x1b[91mred\x1b[0m and \x1b[1;4mbold\x1b[0m"), "red and bold");
    assert_eq!(strip_colors("a\x1bb"), "a\x1bb");
}

#[test]
fn a_failed_conversion_stops_a_translated_script_and_fails_elsewhere() {
    assert!(matches!(failed_conversion::<()>("int", "no"), Err(Flow::Fail(m)) if m == "int: no"));
    let before = crate::value::set_powershell_text(true);
    let stopped = failed_conversion::<()>("int", "no");
    crate::value::set_powershell_text(before);
    assert!(matches!(stopped, Err(Flow::Error(m)) if m == "int: no"));
}

#[test]
fn many_regular_expressions_are_kept_and_still_found() {
    for n in 0..300 {
        assert!(regex(&format!("a{{{n}}}")).is_ok());
    }
    assert!(regex("a{0}").unwrap().is_match("").unwrap());
}

#[test]
fn subjects_and_paths_of_values() {
    assert_eq!(subjects(Some(vec![s("in")]), vec![]), vec![s("in")]);
    assert_eq!(subjects(Some(vec![s("in")]), vec![Value::list(vec![s("a"), s("b")])]), vec![s("a"), s("b")]);
    assert!(subjects(None, vec![]).is_empty());
}

#[test]
fn every_command_has_its_usage_and_a_unique_name() {
    let mut names: Vec<&str> = all().map(|c| c.name).collect();
    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count);
    assert!(usage("ls").unwrap().starts_with("ls [-a]"));
    assert!(find("nothing").is_none());
}

#[test]
fn regexes_are_kept_and_bad_ones_say_why() {
    assert!(regex("a+").unwrap().is_match("caab").unwrap());
    assert!(regex("(").unwrap_err().contains("isn't a regular expression"));
}

/// `--help` quoted or from a variable is a value, not a request for the usage: `save f.txt '--help'` showed save's
/// usage and wrote nothing.
#[test]
fn help_quoted_or_from_a_variable_is_a_value() {
    let dir = crate::testing::temp_dir("help-value");
    let (out, err, code) = crate::testing::run(&dir, "save a.txt '--help'; let h = '--help'; save b.txt $h; echo done");
    assert_eq!((out.as_str(), err.as_str(), code), ("done\n", "", 0));
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "--help\n");
    assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "--help\n");
    assert!(crate::testing::run(&dir, "save --help").0.starts_with("save [-a]"));
}
