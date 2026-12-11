//! The tests of the text commands.

use super::*;
use crate::builtins::testkit::{fails, ok};
use crate::testing::{run, temp_dir};

fn out(script: &str) -> String {
    run(&temp_dir("text"), script).0
}

#[test]
fn echo_outputs_values_and_print_writes_colors_to_the_terminal() {
    assert_eq!(out("echo hello world; echo ([1, 2]); echo"), "hello world\n1\n2\n\n");
    assert_eq!(out("print -c Red -n hi; print -b blue x"), "\x1b[91mhi\x1b[0m\x1b[104mx\x1b[0m\n");
    assert_eq!(out("let x = (print not-captured); $x == null"), "not-captured\ntrue\n");
    let (_, err, code) = run(&temp_dir("text"), "print -c nocolor x");
    assert!(err.contains("print: no color 'nocolor'") && code == 1, "{err}");
}

#[test]
fn echo_takes_input_one_value_as_itself_and_several_as_text() {
    assert_eq!(ok("[1, 2] | echo; (echo ([1, 2])) | count; echo a 1 true"), "1\n2\n2\na 1 true\n");
}

#[test]
fn print_and_eprint_write_input_and_every_color() {
    assert_eq!(ok("[\"a\", \"b\"] | print; print --foregroundcolor darkgray --backgroundcolor DarkRed --nonewline x; print 1 2"), "a b\n\x1b[90;41mx\x1b[0m1 2\n");
    let colors = [
        ("black", 30),
        ("darkred", 31),
        ("darkgreen", 32),
        ("darkyellow", 33),
        ("darkblue", 34),
        ("darkmagenta", 35),
        ("darkcyan", 36),
        ("gray", 37),
        ("grey", 37),
        ("darkgrey", 90),
        ("red", 91),
        ("green", 92),
        ("yellow", 93),
        ("blue", 94),
        ("magenta", 95),
        ("cyan", 96),
        ("white", 97),
    ];
    for (name, code) in colors {
        assert_eq!(ok(&format!("print -n -c {name} x")), format!("\x1b[{code}mx\x1b[0m"));
    }
    let (out, err, code) = run(&temp_dir("text"), "eprint -c yellow careful; eprint plain; [\"piped\"] | eprint -n");
    assert_eq!((out.as_str(), err.as_str(), code), ("", "\x1b[93mcareful\x1b[0m\nplain\npiped", 0));
    assert!(fails("print -b nothing x").contains("print: no color 'nothing'"));
    assert!(fails("eprint -c nothing x").contains("eprint: no color 'nothing'"));
}

#[test]
fn composite_formatting_as_dotnet_does() {
    let values = [Value::from("ab"), Value::Float(1234.5), Value::Int(7)];
    assert_eq!(composite("{0,-4}|{1,10:N2}|{2:D3}|{{x}}", &values).unwrap(), "ab  |  1,234.50|007|{x}");
    assert_eq!(composite("{1:N1} MB {1:0.0}", &values).unwrap(), "1,234.5 MB 1234.5");
    assert!(composite("{3}", &values).unwrap_err().contains("only 3 values"));
    assert_eq!(out("format \"{0:X} {1:P0}\" 255 0.5"), "FF 50%\n");
}

#[test]
fn composite_formats_numbers_as_dotnet_writes_them() {
    let f = |spec: &str, value: Value| composite(&format!("{{0:{spec}}}"), &[value]).unwrap();
    assert_eq!(f("N", Value::Float(-1234567.891)), "-1,234,567.89");
    assert_eq!(f("N0", Value::Int(999)), "999");
    assert_eq!(f("F", Value::Int(3)), "3.00");
    assert_eq!(f("F1", Value::Float(-0.25)), "-0.2");
    assert_eq!(f("D", Value::Int(-42)), "-42");
    assert_eq!(f("x4", Value::Int(255)), "00ff");
    assert_eq!(f("X", Value::Int(-1)), "FFFFFFFF");
    assert_eq!(f("X", Value::Int(-4_294_967_296)), "FFFFFFFF00000000");
    assert_eq!(f("P1", Value::Float(0.12345)), "12.3%");
    assert_eq!(f("P", Value::Float(12.5)), "1,250.00%");
    assert_eq!(f("E2", Value::Float(1234.5)), "1.23E+003");
    assert_eq!(f("e", Value::Float(-0.000123)), "-1.230000e-004");
    assert_eq!(f("E1", Value::Float(9.96)), "1.0E+001");
    assert_eq!(f("E0", Value::Int(0)), "0E+000");
    assert_eq!(f("#,##0.00", Value::Float(1234567.5)), "1,234,567.50");
    assert_eq!(f("0000", Value::Int(7)), "0007");
    assert_eq!(f("00.0", Value::Float(-3.25)), "-03.3");
    assert_eq!(f("#", Value::Float(2.4)), "2");
    assert_eq!(f("G", Value::Float(2.5)), "2.5");
    assert_eq!(f("N2", Value::Str("not a number".into())), "not a number");
    // (.NET writes infinity as ∞ in every format, where Rust's own text was written: inf)
    assert_eq!(f("F2", Value::Float(f64::INFINITY)), "∞");
    assert_eq!(f("N2", Value::Float(f64::NEG_INFINITY)), "-∞");
    assert_eq!(f("0.00", Value::Float(f64::INFINITY)), "∞");
    assert_eq!(f("P1", Value::Float(f64::NAN)), "NaN");
    assert_eq!(f("E2", Value::Float(f64::NAN)), "NaN");
    assert_eq!(composite("{0} {0,5} {0,-5}|", &[Value::Bool(true)]).unwrap(), "true  true true |");
}

#[test]
fn numbers_are_rounded_as_dotnet_formats_them() {
    // (Ties a number really is: .NET's standard formats round them to even, its custom ones away from zero, as
    // pwsh writes them: rounding every tie up wrote 2.25 as 2.3 with F1, 2026-12-10)
    let f = |spec: &str, n: f64| composite(&format!("{{0:{spec}}}"), &[Value::Float(n)]).unwrap();
    assert_eq!(f("F2", 0.125), "0.12");
    assert_eq!(f("N0", 2.5), "2");
    assert_eq!(f("N0", 3.5), "4");
    assert_eq!(f("N0", 1234.5), "1,234");
    assert_eq!(f("F1", -0.25), "-0.2");
    assert_eq!(f("F1", 2.25), "2.2");
    assert_eq!(f("C1", 2.25), "$2.2");
    assert_eq!(f("P0", 0.125), "12%");
    assert_eq!(f("E1", 1.25), "1.2E+000");
    assert_eq!(f("0.0", 0.25), "0.3");
    assert_eq!(f("0", 2.5), "3");
    assert_eq!(f("#.#", 2.25), "2.3");
    assert_eq!(f("0.00", 0.125), "0.13");
    // (A number a little under the tie is rounded down: 2.675 is really 2.67499999...)
    assert_eq!(f("F2", 2.675), "2.67");
    assert_eq!(f("F2", 9.999), "10.00");
}

#[test]
fn composite_formats_dates_and_lengths_of_time() {
    let date = crate::clock::Date::utc(1_772_719_629_250);
    assert_eq!(composite("{0:yyyy-MM-dd HH:mm:ss.fff}", &[Value::Date(date)]).unwrap(), "2026-03-05 14:07:09.250");
    let span = Value::Span(90_061.5);
    assert_eq!(composite("{0}|{0:c}|{0:d\\.hh\\:mm\\:ss}|{0:%s}|{0:mm' min'}|{0:ss\\.fff}|{0:hh-mm}|{0:s\\}", &[span]).unwrap(), "1.01:01:01.5000000|1.01:01:01.5000000|1.01:01:01|1|01 min|01.500|01-01|1");
    assert_eq!(ok("format '{0:mm\\:ss}' (span --seconds 75)"), "01:15\n");
}

#[test]
fn composite_says_what_it_cant_read() {
    assert!(composite("{x}", &[]).unwrap_err().contains("'{x}' needs a number"));
    assert!(composite("{0,wide}", &[Value::Int(1)]).unwrap_err().contains("'{0,wide}' has an alignment that isn't a number"));
    assert_eq!(composite("{0", &[Value::Int(1)]).unwrap(), "1");
    assert_eq!(composite("a}b", &[]).unwrap(), "a}b");
    assert!(fails("format").contains("format: needs a template"));
    assert!(fails("format '{1}' a").contains("format: has {1} but only 1 values"));
    assert_eq!(ok("format '{0}-{1}-{2}' ([1, 2]) 3"), "1-2-3\n");
}

#[test]
fn split_join_and_lines() {
    assert_eq!(out("\"a,b,,c\" | split , | count; split -r '\\s+' \"x  y z\" | join -; \"a b\" | split"), "4\nx-y-z\na\nb\n");
    assert_eq!(out("[1, 2, 3] | join \", \"; \"one\\ntwo\" | lines | last"), "1, 2, 3\ntwo\n");
}

#[test]
fn split_takes_counts_regular_expressions_and_empty_separators() {
    assert_eq!(ok("split , 'a,b,c' | join '|'; split --count 2 , 'a,b,c' | join '|'; split -n 0 , 'a,b' | join '|'"), "a|b|c\na|b,c\na|b\n");
    assert_eq!(ok("split -r '(,)' 'a,b' | join '|'; split -r -n 2 ',' 'a,b,c' | join '|'; split -r '' 'ab' | join '|'; split '' 'xyz' | join '|'"), "a|,|b\na|b,c\na|b\nx|y|z\n");
    assert_eq!(ok("split -r '(x)?,' 'a,b' | join '|'; [\"1 2\", \"3\"] | split | join '|'; '  lead  trail  ' | split | count"), "a|b\n1|2|3\n2\n");
    assert!(fails("split ,").contains("split: needs text, as an argument or piped to it"));
    assert!(fails("split -r '(' 'a'").contains("split: '(' isn't a regular expression it can read"));
    assert!(fails("split --count x , a").contains("split: --count needs a number, not 'x'"));
}

#[test]
fn join_lines_and_their_failures() {
    assert_eq!(ok("join; join - a b; join + ([1, 2]) 3; [\"x\"] | join; \"a\\r\\nb\\n\" | lines | count; lines \"p\\nq\""), "\na-b\n1+2+3\nx\n2\np\nq\n");
    assert!(fails("lines").contains("lines: needs text, as an argument or piped to it"));
}

#[test]
fn trimming_casing_and_replacing() {
    assert_eq!(out("trim \"  x  \"; \"--x--\" | trim -; \"  x\" | trim-start; upper abc; \"ABC\" | lower"), "x\nx\nx\nABC\nabc\n");
    assert_eq!(out("replace a b banana; \"a.js\" | replace -r '\\.js$' '.min.js'; replace -i A x aA; replace -r '(\\w+)@' '$1 at ' me@x"), "bbnbnb\na.min.js\nxx\nme at x\n");
}

#[test]
fn trim_takes_characters_and_input_at_either_end() {
    assert_eq!(
        ok("trim-start '-+' '+-x-+'; trim-end '-+' '+-x-+'; trim-end '  x  ' | len; [\" a \", \" b \"] | trim | join ,; \"..x..\" | trim-start .; \"..x..\" | trim-end .; trim ''"),
        "x-+\n+-x\n3\na,b\nx..\n..x\n\n"
    );
    assert_eq!(ok("upper ([\"a\", \"b\"]) | join; [\"Q\"] | lower; upper ''"), "AB\nq\n\n");
    assert!(fails("trim").contains("trim: needs text, as an argument or piped to it"));
    assert!(fails("trim-start").contains("trim-start: needs text"));
    assert!(fails("trim-end").contains("trim-end: needs text"));
    assert!(fails("upper").contains("upper: needs text"));
    assert!(fails("lower").contains("lower: needs text"));
}

#[test]
fn replace_counts_ignores_case_and_keeps_text_as_written() {
    assert_eq!(
        ok("replace --count 1 a b aaa; replace -r -n 2 a b aaaa; replace -r -i '^A' x abc; replace -i '.' '$' 'a.b.c'; replace '' x abc; replace -t a '$0' abc; [\"ab\", \"cb\"] | replace b d | join ,; replace -r 'a' '$$' xa"),
        "baa\nbbaa\nxbc\na$b$c\nabc\n$0bc\nad,cd\nx$\n"
    );
    assert!(fails("replace a b").contains("replace: needs text, as an argument or piped to it"));
    assert!(fails("[\"x\"] | replace a").contains("replace: needs what to replace and what with"));
    assert!(fails("replace -r '(' x abc").contains("replace: '(' isn't a regular expression it can read"));
    assert!(fails("replace -r -i '(' x abc").contains("replace: '(' isn't a regular expression it can read"));
    assert!(fails("replace -r -n 1 '(' x abc").contains("replace: '(' isn't a regular expression it can read"));
    assert!(fails("replace --count no a b c").contains("replace: --count needs a number, not 'no'"));
}

#[test]
fn looking_inside_text_and_lists() {
    assert_eq!(
        out("contains an banana; contains 2 ([1, 2]); \"Hello\" | starts-with -i he; ends-with lo Hello; index-of n banana; substr 1 3 banana; len banana; len ([1, 2])"),
        "true\ntrue\ntrue\ntrue\n2\nana\n6\n2\n"
    );
    assert_eq!(out("html-encode \"<a href='x'>&</a>\"; replace -r --text 'a(b)' '$1$' xaby"), "&lt;a href=&#39;x&#39;&gt;&amp;&lt;/a&gt;\nx$1$y\n");
    assert_eq!(out("like '*.MIN.js' app.min.js; like -c '*.MIN.js' app.min.js; regex-escape a.b"), "true\nfalse\na\\.b\n");
}

#[test]
fn substr_and_len_take_every_form() {
    assert_eq!(ok("substr 2 hello; substr -3 2 hello; substr 10 hello; substr 1 99 hello; substr 1 -1 hello; [\"héllo\"] | substr 1 2; substr 0 ''"), "llo\nhe\n\nello\n\nél\n\n");
    assert_eq!(ok("len héllo; len {a: 1, b: 2}; len (null); len 12345; len 1.5; len (1 + 9); [1, 2, 3] | len; \"one\" | len"), "5\n2\n0\n5\n3\n2\n3\n3\n");
    assert!(fails("substr 1").contains("substr: needs text, as an argument or piped to it"));
    assert!(fails("[\"x\"] | substr").contains("substr: needs where to start"));
    assert!(fails("substr x hello").contains("substr: needs where to start"));
    assert!(fails("len").contains("len: needs a value"));
}

#[test]
fn contains_starts_with_and_ends_with_ignore_case_with_i() {
    assert_eq!(
        ok("contains -i A ([\"a\"]); contains A ([\"a\"]); contains name {name: 1}; contains x {name: 1}; contains -i AN banana; contains AN banana; [1, 2] | contains 2; \"abc\" | contains b"),
        "true\nfalse\ntrue\nfalse\ntrue\nfalse\ntrue\ntrue\n"
    );
    assert_eq!(ok("starts-with He Hello; starts-with he Hello; ends-with -i LO Hello; [\"ab\", \"ba\"] | ends-with a | join ,"), "true\nfalse\ntrue\nfalse,true\n");
    assert!(fails("contains").contains("contains: needs what to look for"));
    assert!(fails("contains x").contains("contains: needs where to look"));
    assert!(fails("starts-with x").contains("starts-with: needs text"));
    assert!(fails("[\"x\"] | ends-with").contains("ends-with: needs the text to look for"));
}

#[test]
fn index_of_finds_text_from_a_place_last_or_in_a_list() {
    assert_eq!(
        ok("index-of a banana; index-of --last a banana; index-of --from 2 a banana; index-of --from 99 a banana; index-of z banana; index-of 2 ([1, 2, 3]); index-of 9 ([1]); index-of l héllo; [\"xa\", \"ax\"] | index-of a | join ,"),
        "1\n5\n3\n-1\n-1\n1\n-1\n2\n1,0\n"
    );
    assert!(fails("index-of").contains("index-of: needs what to look for"));
    assert!(fails("index-of a").contains("index-of: needs text"));
    assert!(fails("index-of --from x a b").contains("index-of: --from needs a number, not 'x'"));
}

#[test]
fn chars_and_char_turn_text_and_numbers_into_each_other() {
    assert_eq!(ok("join , (chars héy); [\"ab\", \"c\"] | chars | each { $it | join + }; (chars '') | count"), "h,é,y\na+b\nc\n0\n");
    assert_eq!(ok("char 65; char '66'; char x; char word; [97, 98] | char | join; char --code A (1 + 65) ''; char 1.0"), "A\nB\nx\nw\nab\n65\n66\n0\n\u{1}\n");
    assert!(fails("char -1").contains("char: '-1' isn't a character"));
    assert!(fails("char 55296").contains("char: '55296' isn't a character"));
    assert!(fails("char ''").contains("char: '' isn't a character"));
    assert!(fails("char 99999999999").contains("char: '99999999999' isn't a character"));
}

#[test]
fn like_html_encode_and_regex_escape_take_input() {
    assert_eq!(ok("[\"a.txt\", \"b.md\"] | like *.txt | join ,; like --case-sensitive 'A?' Ab; like a?c abbc"), "true,false\ntrue\nfalse\n");
    assert_eq!(ok("html-encode -d '&lt;b&gt; &quot;q&quot; &#39;s&apos; &amp;amp; &nbsp;'; [\"<\"] | html-encode; html-encode 'pl\"ain'"), "<b> \"q\" 's' &amp; \u{a0}\n&lt;\npl&quot;ain\n");
    assert_eq!(ok("[\"a+b\", \"(c)\"] | regex-escape | join ' '; html-encode '-d'"), "a\\+b \\(c\\)\n-d\n");
    assert!(fails("like *").contains("like: needs text"));
    assert!(fails("[\"x\"] | like").contains("like: needs a pattern"));
    assert!(fails("html-encode").contains("html-encode: needs text"));
    assert!(fails("regex-escape").contains("regex-escape: needs text"));
}

#[test]
fn json_in_and_out() {
    assert_eq!(out("let v = ('{\"name\": \"app\", \"tags\": [1, 2]}' | from-json); $v.name; $v.tags[1]; to-json --compress $v"), "app\n2\n{\"name\":\"app\",\"tags\":[1,2]}\n");
    assert_eq!(out("{a: 1} | to-json"), "{\n  \"a\": 1\n}\n");
}

#[test]
fn json_is_read_from_lines_and_written_from_input_and_says_what_it_cant() {
    assert_eq!(ok("([\"[1,\", \"2]\"] | from-json).count; (from-json '{\"a\": null}').a == null; [1, 2] | to-json --compress; to-json --depth 5 --compress 'x'"), "2\ntrue\n[1,2]\n\"x\"\n");
    assert!(fails("from-json").contains("from-json: needs JSON text"));
    assert!(fails("from-json '{'").contains("from-json: "));
    assert!(fails("to-json").contains("to-json: needs a value"));
}

/// A format asking for billions of digits or spaces (`{0:D999999999}`, `{0,999999999}`) made text that large, so a
/// format string could run the memory out; as .NET refuses an alignment of a million or more, both are refused.
#[test]
fn formats_asking_for_millions_of_characters_are_refused() {
    for template in ["{0:D999999999}", "{0:F9999999999}", "{0:X1000000}", "{0,999999999}", "{0,-1000000}"] {
        let error = composite(template, &[Value::Int(5)]).unwrap_err();
        assert!(error.contains("1000000"), "{template}: {error}");
    }
    assert_eq!(composite("{0:D5}|{0,4}|{0:F2}", &[Value::Int(5)]).unwrap(), "00005|   5|5.00");
}
