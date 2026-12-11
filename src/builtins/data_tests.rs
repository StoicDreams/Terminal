//! The tests of the data commands.

use crate::builtins::testkit::{fails, ok};
use crate::testing::{run, temp_dir};

fn out(script: &str) -> String {
    let dir = temp_dir("data");
    let (out, err, _) = run(&dir, script);
    assert_eq!(err, "", "{script}");
    out
}

#[test]
fn regex_matches_read_as_dotnet_matches() {
    assert_eq!(out("let m = (regex-match '<loc>(https?://[^/<]+)' '<loc>https://x.com/a</loc>')\necho $m.success $m.groups[1].value $m.index"), "true https://x.com 0\n");
    assert_eq!(out("let m = (regex-match 'z' 'abc')\necho $m.Success"), "false\n");
    assert_eq!(out("(regex-match -a '\\d' 'a1b22') | get value | join ,"), "1,2,2\n");
    assert_eq!(out("(regex-match -i '(?<word>AB)' 'xab').groups.word.value"), "ab\n");
}

#[test]
fn lines_are_matched_as_select_string_matches_them() {
    let dir = temp_dir("match-lines");
    std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\nversion = \"0.1.5\"\n").unwrap();
    let (out, err, _) = run(&dir, "let m = (match-lines 'VERSION = \"(.+)\"' --path Cargo.toml)\necho $m.LineNumber $m.Matches[0].Groups[1].Value $m.Filename\nmatch-lines --show -c 'name' --path Cargo.toml\nmatch-lines -q nothing --path Cargo.toml\n[\"a\", \"b.c\"] | match-lines -s . | get line");
    assert_eq!(err, "");
    let path = crate::value::path_text(&dir.join("Cargo.toml"));
    assert_eq!(out, format!("3 0.1.5 Cargo.toml\n{path}:2:name = \"x\"\nfalse\nb.c\n"));
}

#[test]
fn hashes_encodings_and_random_values() {
    assert_eq!(out("hash 'abc'"), "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD\n");
    assert_eq!(out("hash -a md5 'abc' | lower"), "900150983cd24fb0d6963f7d28e17f72\n");
    assert_eq!(out("base64 (bytes 'Man')\nbase64 -d 'TWFu'\nbytes -d ([77, 97])"), "TWFu\nMan\nMa\n");
    assert_eq!(out("url-encode 'a b&c/é'\nurl-decode 'a%20b+c'"), "a%20b%26c%2F%C3%A9\na b c\n");
    assert_eq!(out("let g = (guid)\necho ($g =~ '^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$') (len (guid --format N))"), "true 32\n");
    assert_eq!(out("let n = (random --min 3 --max 5)\necho ($n >= 3 && $n < 5)\n[1, 2, 3] | random --count 3 | sort | join ,"), "true\n1,2,3\n");
}

#[test]
fn lists_in_variables_change_as_queues_stacks_and_sets() {
    assert_eq!(out("let q = [1, 2, 3]\nlet first = (var-shift q)\nlet last = (var-pop q)\necho $first $last $q"), "1 3 2\n");
    assert_eq!(out("let seen = []\nvar-add-unique seen a\nvar-add-unique seen a\nvar-add-unique -i seen A\necho $seen"), "true\nfalse\nfalse\na\n");
    assert_eq!(out("let l = [1, 2, 1]\nvar-remove l 1\n$l | join \" \"\nvar-remove l 9"), "true\n2 1\nfalse\n");
}

#[test]
fn dates_spans_and_versions() {
    // (The played clock: 2026-03-05 14:07:09.250 UTC, an hour behind UTC locally)
    assert_eq!(out("date --format 'yyyy-MM-dd HH:mm'\ndate -u --format '%H:%M'"), "2026-03-05 13:07\n14:07\n");
    assert_eq!(out("let d = (date-add --days 1 --hours 2 (date --parse '2026-03-05 10:00'))\necho ($d | date --format s)"), "2026-03-06T12:00:00\n");
    assert_eq!(out("let a = (date --parse '2026-03-05 10:00')\nlet b = (date --parse '2026-03-05 10:01:30')\nlet s = $b - $a\necho $s $s.TotalSeconds ($a < $b) (($a + (span --minutes 2)) > $b)"), "00:01:30 90 true true\n");
    assert_eq!(out("let d = (date --parse '2026-01-31 08:00')\n(date-add --months 1 $d).Day"), "28\n");
    assert_eq!(out("let v = (version '0.21.3')\necho ($v < (version 0.22.0)) $v.Major $v.Build ($v == '0.21.3') ((version 1.10) > (version 1.9))"), "true 0 3 true true\n");
}

#[test]
fn regex_match_reads_input_cases_and_groups_that_didnt_take_part() {
    assert_eq!(ok("let m = (regex-match '(a)|(b)' 'xb'); echo $m.Index $m.Length $m.Groups[1].Success $m.Groups[2].Index; [\"a1\", \"b\"] | regex-match '\\d' | get Success | join ,"), "1 1 false 1\ntrue,false\n");
    assert_eq!(ok("(regex-match 'é(x)' 'aéx').Groups[1].Index; (regex-match -a 'z' 'abc').count; (regex-match -i -a 'A' 'aA').count"), "2\n0\n2\n");
    assert!(fails("regex-match").contains("regex-match: needs a pattern"));
    assert!(fails("regex-match '(' x").contains("regex-match: '(' isn't a regular expression it can read"));
    // (The failure names the pattern as written, not with the (?i) that -i adds)
    assert!(fails("regex-match -i '(' x").contains("regex-match: '(' isn't a regular expression it can read"));
}

#[test]
fn match_lines_takes_every_flag() {
    let dir = temp_dir("match-lines-flags");
    std::fs::write(dir.join("a.log"), "Error one\nfine\nerror two error\n").unwrap();
    std::fs::write(dir.join("b.log"), "ERROR three\n").unwrap();
    let path = |name: &str| crate::value::path_text(&dir.join(name));
    let (out, err, _) = run(
        &dir,
        "(match-lines error --path a.log).count; (match-lines -c error --path a.log).LineNumber; (match-lines -v error --path a.log).Line; (match-lines -a error --path a.log)[1].Matches.count; match-lines --show error --path '*.log'; (match-lines --first error --path ([\"a.log\", \"b.log\"])).LineNumber; match-lines -q fine --path a.log; (match-lines ([\"nothing\", \"fine\"]) --path (stat a.log)).Pattern; ls a.log | match-lines -s 'two' | get LineNumber; [\"a.b\", \"axb\"] | match-lines a.b | count; match-lines -q x ''",
    );
    assert_eq!(err, "");
    assert_eq!(out, format!("2\n3\nfine\n2\n{0}:1:Error one\n{0}:3:error two error\n{1}:1:ERROR three\n1\ntrue\nfine\n3\n2\nfalse\n", path("a.log"), path("b.log")));
    assert_eq!(ok("[\"x1\", \"y\"] | match-lines --show '\\d'; match-lines x"), "x1\n");
    assert!(fails("match-lines").contains("match-lines: needs a pattern"));
    assert!(fails("match-lines '(' x").contains("match-lines: '(' isn't a regular expression it can read"));
    assert!(fails("match-lines -c '(' x").contains("match-lines: '(' isn't a regular expression it can read"));
    assert!(fails("match-lines x --path missing.txt").contains("match-lines: "));
    assert!(fails("match-lines x --path missing.txt").contains("missing.txt: "));
}

#[test]
fn guids_are_written_in_every_dotnet_format() {
    assert_eq!(
        ok("(guid --format D) =~ '^[0-9a-f]{8}-[0-9a-f]{4}-4'; (guid -f b) =~ '^\\{[0-9a-f-]{36}\\}$'; (guid --format P) =~ '^\\([0-9a-f-]{36}\\)$'; (guid -f n) =~ '^[0-9a-f]{32}$'; (guid) != (guid)"),
        "true\ntrue\ntrue\ntrue\ntrue\n"
    );
    assert!(fails("guid --format x").contains("guid: no format 'X' (N, D, B or P)"));
}

#[test]
fn random_picks_numbers_in_range_and_items_from_input_or_arguments() {
    assert_eq!(ok("let n = (random); ($n >= 0) && ($n < 2147483647); (random --minimum -3 --maximum -2); random --count 2 a b c | count; [1, 2] | random --count 0 | count; random --count 9 ([1, 2]) | count; echo (random --max 1)"), "true\n-3\n2\n0\n2\n0\n");
    assert!(fails("random --min 5 --max 5").contains("random: --max (5) must be more than --min (5)"));
    assert!(fails("random --min x").contains("random: --min needs a number, not 'x'"));
    assert!(fails("random --count x a b").contains("random: --count needs a number, not 'x'"));
}

#[test]
fn random_over_every_whole_number_doesnt_overflow() {
    // (max - min overflowed a whole number: it once panicked)
    assert_eq!(ok("let n = (random --min -9223372036854775808 --max 9223372036854775807); is-type $n int"), "true\n");
}

#[test]
fn hashes_take_every_algorithm_keys_bytes_and_files() {
    assert_eq!(
        ok("hash -a sha1 abc; hash --algorithm SHA384 '' | len; hash -a sha512 abc | len; hash -a MD5 ''"),
        "A9993E364706816ABA3E25717850C26C9CD0D89D\n96\n128\nD41D8CD98F00B204E9800998ECF8427E\n"
    );
    assert_eq!(
        ok("hash --key key 'The quick brown fox jumps over the lazy dog' | lower; hash -k ([107, 101, 121]) -a md5 'The quick brown fox jumps over the lazy dog' | lower"),
        "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8\n80070713463e7749b90c2dc24911e275\n"
    );
    assert_eq!(ok("(hash --bytes abc).count; [97, 98, 99] | hash | substr 0 8; hash ([97, 98, 99]) | substr 0 8; [\"a\", \"b\"] | hash -a md5 | count"), "32\nBA7816BF\nBA7816BF\n2\n");
    let dir = temp_dir("hash-file");
    std::fs::write(dir.join("f.txt"), "abc").unwrap();
    let (out, err, _) = run(&dir, "let h = (hash --file f.txt); echo $h.Algorithm ($h.Hash | substr 0 8) (basename $h.Path); (hash (stat f.txt)).Hash | substr 0 8; (hash ({Stream: \"f.txt\"})).Hash | substr 0 8; ls f.txt | hash -a md5 | get Algorithm");
    assert_eq!((out.as_str(), err.as_str()), ("SHA256 BA7816BF f.txt\nBA7816BF\nBA7816BF\nMD5\n", ""));
    assert!(fails("hash -a sha3 abc").contains("hash: no algorithm 'SHA3' (SHA256, SHA512, SHA384, SHA1 or MD5)"));
    assert!(fails("hash --file missing.txt").contains("hash: "));
    assert!(fails("hash ({Stream: \"missing.txt\"})").contains("hash: "));
}

#[test]
fn base64_reads_and_writes_text_and_bytes() {
    assert_eq!(ok("base64 hi; base64 -d aGk=; join , (base64 -d --bytes aGk=); [104, 105] | base64; [\"aGk=\"] | base64 -d; base64 ''"), "aGk=\nhi\n104,105\naGk=\nhi\n\n");
    assert!(fails("base64").contains("base64: needs a value"));
    assert!(fails("base64 -d '!!'").contains("base64: that isn't Base64"));
}

#[test]
fn bytes_read_and_write_text_in_encodings_and_whole_numbers() {
    assert_eq!(
        ok("join , (bytes hé); join , (bytes -e ascii hé); join , (bytes --encoding unicode hé); join , (bytes -e UTF-16 A); join , (bytes -e default A); bytes -d -e unicode ([104, 0, 105]); bytes -d ([104, 105]); [104] | bytes -d; join , ([\"a\"] | bytes)"),
        "104,195,169\n104,63\n104,0,233,0\n65,0\n65\nhi\nhi\nh\n97\n"
    );
    assert_eq!(
        ok("join , (bytes --int32 258); join , (bytes --int64 -1); bytes --int32 -d ([2, 1, 0, 0]); bytes --int64 -d ([255, 255, 255, 255, 255, 255, 255, 255]); [255, 255, 255, 255] | bytes --int32 -d; bytes --int32 -d ([1])"),
        "2,1,0,0\n255,255,255,255,255,255,255,255\n258\n-1\n-1\n1\n"
    );
    assert!(fails("bytes").contains("bytes: needs a value"));
    assert!(fails("bytes -e ebcdic x").contains("bytes: no encoding 'ebcdic' (utf8, ascii or unicode)"));
    assert!(fails("bytes --int32 x").contains("bytes: 'x' isn't a whole number"));
}

#[test]
fn urls_are_encoded_and_decoded_from_input_and_odd_escapes() {
    assert_eq!(ok("[\"a b\", \"~-_.\"] | url-encode | join ,; url-decode '%zz%4'; url-decode '100%'; [\"%41\"] | url-decode"), "a%20b,~-_.\n%zz%4\n100%\nA\n");
}

#[test]
fn url_decode_keeps_a_character_of_several_bytes_after_a_percent() {
    // (It once cut the text inside the character and panicked)
    assert_eq!(ok("url-decode '%aé'; url-decode '%é1'"), "%aé\n%é1\n");
}

#[test]
fn lists_in_variables_say_when_theyre_empty_or_unnamed() {
    assert_eq!(ok("let q = [1, 2]; var-shift '$q'; var-pop q | count; let s = [\"A\", \"a\", \"b\"]; var-remove -a -i s a; echo $s; var-remove -i s B; $s.count; let one = 5; var-pop one; echo $one.count"), "1\n1\ntrue\nb\ntrue\n0\n5\n0\n");
    assert!(fails("var-shift").contains("var-shift: needs a variable's name"));
    assert!(fails("let e = []; var-shift e").contains("var-shift: $e is empty"));
    assert!(fails("var-pop none").contains("var-pop: $none is empty"));
    assert!(fails("let l = []; var-add-unique l").contains("var-add-unique: needs the value to add"));
    assert!(fails("let l = []; var-remove l").contains("var-remove: needs the value to take out"));
}

#[test]
fn lists_in_variables_change_where_the_variable_is() {
    assert_eq!(ok("let q = [1, 2]; fn take() { var-shift q }; take; $q"), "1\n2\n");
}

#[test]
fn dates_are_read_written_and_given_as_unix_seconds() {
    // (The played clock: 2026-03-05 14:07:09.250 UTC, local an hour behind)
    assert_eq!(ok("date --unix; date -u --format HH:mm:ss; date --format '%Y/%m/%d %H:%M:%S'; (date).Hour; (date -u).Hour"), "1772719629\n14:07:09\n2026/03/05 13:07:09\n13\n14\n");
    assert_eq!(
        ok("date --unix 0 -u --format s; date --unix (1 + 0) -u --format s; (date --parse 2026-01-02).Day; date -p '2026-03-05 10:00' --format HH:mm; '2026-07-01' | date --format MM; date (date --parse 2026-02-03) --format dd"),
        "1970-01-01T00:00:00\n1970-01-01T00:00:01\n2\n10:00\n07\n03\n"
    );
    assert!(fails("date --parse 'not a date'").contains("date: 'not a date' isn't a date it can read"));
}

#[test]
fn a_unix_time_too_far_from_1970_says_so() {
    // (Its milliseconds overflowed a whole number: it once panicked)
    assert!(fails("date --unix 9223372036854775807").contains("date: '9223372036854775807' is too far from 1970 to be a date"));
}

#[test]
fn date_add_moves_dates_by_every_part() {
    let base = "let d = (date --parse '2026-03-05 10:00:00')";
    assert_eq!(
        ok(&format!("{base}; date-add --years 1 $d | date --format yyyy; date-add --months -3 $d | date --format yyyy-MM; date-add --minutes 90 $d | date --format HH:mm; date-add --seconds -1 --ms 500 $d | date --format HH:mm:ss.fff; date-add --days 0.5 $d | date --format HH; [\"2026-01-01\"] | date-add --days 1 | date --format dd; (date-add --hours 1).Hour")),
        "2027\n2025-12\n11:30\n09:59:59.500\n22\n02\n14\n"
    );
    assert!(fails("date-add --days x").contains("date-add: --days needs a number"));
    assert!(fails("date-add --days 1 nonsense").contains("date-add: 'nonsense' isn't a date"));
}

#[test]
fn date_set_changes_each_part_and_says_when_one_is_out_of_range() {
    let base = "let d = (date --parse '2026-03-05 10:20:30')";
    assert_eq!(
        ok(&format!("{base}; date-set --year 2020 --month 2 --day 29 $d | date --format yyyy-MM-dd; date-set --hour 0 --minute 0 --second 0 --ms 5 $d | date --format HH:mm:ss.fff; [$d] | date-set --day 1 | date --format dd; (date-set --minute 1).Minute")),
        "2020-02-29\n00:00:00.005\n01\n1\n"
    );
    for part in ["--month 13", "--day 0", "--hour 24", "--minute 60", "--second -1", "--ms 1000", "--month 2 --day 30", "--year 2026 --month 4 --day 31"] {
        assert!(fails(&format!("{base}; date-set {part} $d")).contains("date-set: a part is out of its range"), "{part}");
    }
    assert!(fails("date-set --day 1 notadate").contains("date-set: 'notadate' isn't a date"));
    assert!(fails("date-set --day x").contains("date-set: --day needs a number, not 'x'"));
}

#[test]
fn spans_are_made_from_parts_or_text() {
    assert_eq!(
        ok("span; span --days 1 --hours 2 --minutes 3 --seconds 4 --ms 5; span --milliseconds 1500; span 01:30:00; span (span --hours 2); (span 1.02:00:00).TotalHours"),
        "00:00:00\n1.02:03:04.0050000\n00:00:01.5000000\n01:30:00\n02:00:00\n26\n"
    );
    assert!(fails("span soon").contains("span: 'soon' isn't a length of time"));
    assert!(fails("span --hours x").contains("span: --hours needs a number"));
}

#[test]
fn is_type_knows_powershells_types() {
    let cases = [
        ("'x'", "string", true),
        ("'x'", "System.Char", true),
        ("(1 + 1)", "int", true),
        ("(1 + 1)", "long", true),
        ("(1 + 1)", "double", false),
        ("(1.5)", "double", true),
        ("(1.5)", "decimal", true),
        ("(1.5)", "valuetype", true),
        ("'x'", "valuetype", false),
        ("(1 == 1)", "bool", true),
        ("(1 == 1)", "switch", true),
        ("([1])", "array", true),
        ("([1])", "object[]", true),
        ("([1, 255])", "byte[]", true),
        ("([1, 256])", "byte[]", false),
        ("{a: 1}", "hashtable", true),
        // (A hashtable isn't an object, as PowerShell's @{} isn't a [pscustomobject]; one made an object is)
        ("{a: 1}", "pscustomobject", false),
        ("(object {a: 1})", "pscustomobject", true),
        ("(list --of 'System.Collections.Generic.List`1[System.Int32]')", "System.Collections.Generic.List[int]", true),
        ("(list --of 'System.Collections.Generic.List`1[System.Int32]')", "array", false),
        ("(date)", "datetime", true),
        ("(span)", "timespan", true),
        ("(version 1.2)", "version", true),
        ("{ 1 }", "scriptblock", true),
        ("(stat f.txt)", "io.fileinfo", true),
        ("(stat .)", "io.fileinfo", false),
        ("(stat .)", "io.directoryinfo", true),
        ("(stat .)", "IO.FileSystemInfo", true),
        ("'x'", "object", true),
        ("(null)", "object", false),
    ];
    let script: Vec<String> = cases.iter().map(|(value, ty, _)| format!("is-type {value} {ty}")).collect();
    let expected: String = cases.iter().map(|(_, _, is)| format!("{is}\n")).collect();
    let dir = temp_dir("is-type");
    std::fs::write(dir.join("f.txt"), "").unwrap();
    let (out, err, _) = run(&dir, &script.join("; "));
    assert_eq!((out, err), (expected, String::new()));
    assert!(fails("is-type 1").contains("is-type: needs a value and a type"));
    assert!(fails("is-type 1 widget").contains("is-type: no type 'widget' it knows"));
}

#[test]
fn type_name_names_dotnets_types() {
    let dir = temp_dir("type-name");
    std::fs::write(dir.join("f.txt"), "").unwrap();
    let (out, err, _) = run(
        &dir,
        "type-name x; type-name (1 + 1); type-name (3000000000 + 0); type-name (1.5); type-name (1 == 1); type-name ([1]); type-name {a: 1}; type-name (date); type-name (span); type-name (version 1.2); type-name { 1 }; type-name (stat .); type-name (stat f.txt); type-name --full {a: 1}; type-name --full { 1 }",
    );
    assert_eq!(err, "");
    assert_eq!(out, "String\nInt32\nInt64\nDouble\nBoolean\nObject[]\nHashtable\nDateTime\nTimeSpan\nVersion\nScriptBlock\nDirectoryInfo\nFileInfo\nSystem.Collections.Hashtable\nSystem.Management.Automation.ScriptBlock\n");
    assert!(fails("type-name").contains("type-name: needs a value"));
    assert!(fails("type-name (null)").contains("type-name: null has no type"));
}

#[test]
fn bits_work_out_each_operation() {
    assert_eq!(ok("bits and 12 10; bits or 12 10; bits xor 12 10; bits shl 1 4; bits shr 256 4; bits not 0; bits shr -16 2"), "8\n14\n6\n16\n16\n-1\n-4\n");
    assert!(fails("bits").contains("bits: needs and, or, xor, shl, shr or not"));
    assert!(fails("bits and 1").contains("bits: and needs 2 numbers"));
    assert!(fails("bits not").contains("bits: not needs 1 numbers"));
    assert!(fails("bits and 1 x").contains("bits: 'x' isn't a whole number"));
    assert!(fails("bits nand 1 2").contains("bits: no 'nand': and, or, xor, shl, shr or not"));
}

#[test]
fn references_read_and_set_the_variable_where_it_is() {
    assert_eq!(
        ok("let x = 1; fn bump(r) { let x = 100; ref-set $r ((ref-get $r) + 1) }; let r = (ref-make x); bump $r; $x; ref-get 5; ref-set 5 6; ref-get; ref-get {Ref: \"x\"} | to-json --compress; ref-set $r; $x == null"),
        "2\n5\n{\"Ref\":\"x\"}\ntrue\n"
    );
    assert!(fails("ref-make").contains("ref-make: needs a variable's name"));
}

#[test]
fn versions_come_from_text_lists_and_versions() {
    assert_eq!(ok("version v1.2; [\"1.0\", \"2.0.1\"] | version | join ' '; version (version 3.4); (version 1.2.3.4).Revision"), "1.2\n1.0 2.0.1\n3.4\n4\n");
    assert!(fails("version 1").contains("version: '1' isn't a version"));
    assert!(fails("version x.y").contains("version: 'x.y' isn't a version"));
}

#[test]
fn a_regular_expression_that_backtracks_without_end_stops_each_command_with_an_error() {
    for script in [
        "regex-match '(a|a)*b' $t",
        "regex-match -a '(a|a)*b' $t",
        "match-lines '(a|a)*b' $t",
        "match-lines -a 'b|(a|a)*c' (\"b\" + $t)",
        "split -r '(a|a)*b' $t",
        "replace -r '(a|a)*b' x $t",
        "replace -r -n 1 '(a|a)*b' x $t",
    ] {
        let err = fails(&format!("let t = \"a\" * 30; {script}"));
        assert!(err.contains("took over") && err.contains("steps, so it was stopped"), "{script}: {err}");
    }
}

#[test]
fn every_flag_taking_a_number_says_when_it_isnt_one() {
    assert!(fails("random --max x").contains("random: --max needs a number, not 'x'"));
    for flag in ["years", "months", "days", "hours", "minutes", "seconds", "ms"] {
        assert!(fails(&format!("date-add --{flag} x")).contains(&format!("date-add: --{flag} needs a number")), "{flag}");
    }
    for flag in ["year", "month", "day", "hour", "minute", "second", "ms"] {
        assert!(fails(&format!("date-set --{flag} x")).contains(&format!("date-set: --{flag} needs a number, not 'x'")), "{flag}");
    }
    for op in ["and", "or", "xor", "shl", "shr"] {
        assert!(fails(&format!("bits {op} 1")).contains(&format!("bits: {op} needs 2 numbers")), "{op}");
    }
    for name in ["var-pop", "var-add-unique", "var-remove"] {
        assert!(fails(name).contains(&format!("{name}: needs a variable's name")), "{name}");
    }
}

#[test]
fn guids_ordered_by_time_and_secure_random_numbers() {
    // (The played clock's milliseconds, 0x019CBE52E3C2, first)
    assert_eq!(out("let g = (guid --v7); echo ($g =~ '^019cbe52-e3c[0-9a-f]-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$')"), "true\n");
    assert_eq!(out("let n = (random --secure --min 5 --max 6); echo $n; [1, 2, 3] | random --secure --count 3 | sort | join ,"), "5\n1,2,3\n");
}

#[test]
fn var_set_sets_or_adds_to_a_variable_where_it_is() {
    assert_eq!(out("let l = [1]\nfn more() { var-set l += ([2]); var-set n = 5 }\nmore\n$l | join ,\n$n"), "1,2\n");
    assert_eq!(out("var-set s = \"a\"; var-set s += \"b\"; $s"), "ab\n");
    assert!(fails("var-set x -= 1").contains("var-set: no operator '-='"));
}

/// A new GUID came from the shell's own numbers, each following from the one before, so one GUID told every one
/// after it; it's from the operating system's randomness, as [guid]::NewGuid's is.
#[test]
fn a_guid_doesnt_follow_from_the_shells_own_numbers() {
    let (mut shell, out, _) = crate::testing::shell_in(&temp_dir("guid-secure"), crate::system::played::Played::default());
    let mut state = super::RANDOM.with(std::cell::Cell::get);
    assert_eq!(shell.run_source("guid --format N"), 0);
    let guid = out.text();
    // (The shell's next numbers, as next_random makes them)
    let predicted: Vec<String> = (0..64)
        .map(|_| {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            crate::hash::hex(&(z ^ (z >> 31)).to_le_bytes()[..6], false)
        })
        .collect();
    assert!(!predicted.iter().any(|p| guid.starts_with(p.as_str())), "{guid}");
    assert_eq!(guid.trim().len(), 32);
}

/// Dates moved or set past .NET's years 1 to 9999 overflowed the milliseconds (stopping the program in a debug
/// build, giving another date in a release one); they fail as DateTime's AddDays and constructor do.
#[test]
fn dates_moved_or_set_out_of_range_fail() {
    for script in ["date-add --days 1e300", "date-add --months 1e19", "date-add --years 20000", "date-add --seconds 9e17", "date-set --year 999999999999", "date-set --year 0"] {
        let error = fails(script);
        assert!(error.contains("outside the years 1 to 9999") || error.contains("out of its range"), "{script}: {error}");
    }
    assert_eq!(ok("(date-add --days 1 (date --parse '2026-01-01')).Day"), "2\n");
}

/// `var-set` with keys after the name changes that part of the variable, as `let name.key[0]` names it; `=` with a
/// list puts its items in place of the ones there.
#[test]
fn var_set_changes_a_part_of_a_variable_named_by_its_keys() {
    assert_eq!(out("let m = {k: [1], n: {v: 1}}\nvar-set m \"k\" += ([2])\nvar-set m \"n\" \"v\" = 5\nvar-set m \"k\" 0 = 7\n$m.k | join ,\n$m.n.v\nvar-set m \"k\" = ([4])\n$m.k | join ,"), "7,2\n5\n4\n");
    assert!(fails("let m = {k: 1}\nvar-set m \"k\" 0 = 2").contains("can't set a part of a int"));
}

/// `clone` gives a new list or map holding the same items, as .NET's Clone does, and other values as they are.
#[test]
fn clone_copies_a_list_or_map() {
    assert_eq!(out("let l = [1, 2]\nlet c = (clone $l)\nlet c += [3]\n$c | join ,\nclone {a: 1} | to-json --compress\nclone \"text\"\n[5] | clone | join ,"), "1,2,3\n{\"a\":1}\ntext\n5\n");
}
