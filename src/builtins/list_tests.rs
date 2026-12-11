//! The tests of the list commands.

use crate::builtins::testkit::{fails, ok};
use crate::testing::{run, temp_dir};

fn out(script: &str) -> String {
    run(&temp_dir("list"), script).0
}

#[test]
fn where_and_each_run_their_block_with_it() {
    assert_eq!(out("1..5 | where { $it % 2 == 1 } | each { $it * 10 }"), "10\n30\n50\n");
    assert_eq!(out("[1, 2, 3] | each { if $it == 2 { continue }; echo $it }"), "1\n3\n");
    assert_eq!(out("let n = (1..4 | where { $it > 2 } | count); $n"), "2\n");
}

#[test]
fn where_and_each_need_blocks_and_each_runs_ones_before_and_after() {
    assert_eq!(ok("where { true }; [1, 2, 3] | each --begin { echo start } --end { echo end } { $it }; [1, 2, 3] | each { if $it == 2 { break }; $it }; each { echo none }"), "start\n1\n2\n3\nend\n1\n");
    assert_eq!(ok("let total = 0; [1, 2] | each --begin { let total = 10 } { let total += $it }; [\"a\", \"\"] | where { $it } | count"), "1\n");
    assert!(fails("[1] | where 1").contains("where: needs a block: { ... }"));
    assert!(fails("[1] | each").contains("each: needs a block: { ... }"));
    assert!(fails("[1] | each --begin x { $it }").contains("each: --begin needs a block"));
    assert!(fails("[1] | each --end x { $it }").contains("each: --end needs a block"));
    assert!(fails("[1] | where { throw 'inside' }").contains("inside"));
}

#[test]
fn entries_and_pick_read_maps_as_powershell_reads_objects() {
    assert_eq!(ok("entries {a: 1, b: 2} | each { \"$($it.Key)=$($it.Value) $($it.Name)\" }; {x: 1} | entries | count; entries 5"), "a=1 a\nb=2 b\n1\n5\n");
    assert_eq!(
        ok("let rows = [{a: 1, b: 2, c: 3}, {a: 4, b: 5, c: 6}]; $rows | pick a c | each { to-json --compress $it }; $rows | pick --exclude b | first | to-json --compress; $rows | pick '*' | last | to-json --compress"),
        "{\"a\":1,\"c\":3}\n{\"a\":4,\"c\":6}\n{\"a\":1,\"c\":3}\n{\"a\":4,\"b\":5,\"c\":6}\n"
    );
    assert_eq!(
        ok("let rows = [{a: 1, b: 2}]; $rows | pick {Name: \"double\", Expression: { $it.a * 2 }} {n: \"copy\", e: \"b\"} {Label: \"none\"} {l: \"L\"} | to-json --compress"),
        "{\"double\":2,\"copy\":2,\"none\":null,\"L\":null}\n"
    );
    assert_eq!(ok("[\"x\", \"y\", \"z\"] | pick --index ([0, 2]) | join ,; [\"x\", \"y\"] | pick --index 1; [5] | pick length | to-json --compress; [\"ab\"] | pick | to-json --compress"), "x,z\ny\n{\"length\":null}\n{}\n");
    assert!(fails("[{a: 1}] | pick {Name: \"x\", Expression: { throw 'bad' }}").contains("bad"));
}

#[test]
fn sorting_picking_and_counting() {
    assert_eq!(out("[\"b\", \"A\", \"c\"] | sort | join ,; [3, 1, 2] | sort -r | first; [1, 1, 2, 1] | unique | join ,"), "A,b,c\n3\n1,2\n");
    assert_eq!(out("[\"b\", \"B\", \"a\"] | sort -u | join ,; [\"b\", \"B\", \"a\"] | sort -u -i | join ,"), "a,B,b\na,B\n");
    assert_eq!(out("[{n: 2}, {n: 1}] | sort --by n | get n | join ,; 1..10 | last 2 | join ,; 1..10 | skip 8 | join ,"), "1,2\n9,10\n9,10\n");
    assert_eq!(out("[1, 2.5, \"3\"] | sum; [{s: 4}, {s: 6}] | sum --by s; [4, 9, 2] | max; [4, 9, 2] | min"), "6.5\n10\n9\n2\n");
}

#[test]
fn sort_takes_blocks_maps_several_keys_and_ordinal_text() {
    let rows = "let rows = [{n: \"b\", v: 2}, {n: \"a\", v: 2}, {n: \"c\", v: 1}]";
    assert_eq!(ok(&format!("{rows}; $rows | sort --by ([\"v\", \"n\"]) | get n | join ,")), "c,a,b\n");
    assert_eq!(ok(&format!("{rows}; $rows | sort --by {{ $it.n }} -r | get n | join ,")), "c,b,a\n");
    assert_eq!(ok(&format!("{rows}; $rows | sort --by ([{{Expression: \"v\", Descending: true}}, \"n\"]) | get n | join ,")), "a,b,c\n");
    assert_eq!(ok(&format!("{rows}; $rows | sort --by ([{{e: {{ $it.v }}, Ascending: false}}, {{Expression: \"n\"}}]) | get n | join ,")), "a,b,c\n");
    assert_eq!(ok(&format!("{rows}; $rows | sort --property v -u | get v | join ,")), "1,2\n");
    assert_eq!(ok("[\"b\", \"B\", \"a\"] | sort --ordinal | join ,; sort 3 1 2 | join ,; [2, \"10\", 1] | sort | join ,; [\"B\", \"b\"] | sort -i -u --descending | join ,"), "B,a,b\n1,2,3\n1,2,10\nb\n");
    assert!(fails("[1] | sort --by ([{Descending: true}])").contains("sort: a map to sort by needs its Expression"));
    assert!(fails("[1] | sort --by { throw 'bad key' }").contains("bad key"));
}

#[test]
fn first_last_skip_count_and_reverse_take_how_many() {
    assert_eq!(
        ok("1..5 | first 2 | join ,; 1..5 | first 0 | count; 1..5 | first | join ,; 1..3 | last 9 | join ,; 1..3 | last | join ,; 1..3 | skip | join ,; first 3 | count; count 1 2 3; count ([1, 2]); count; 1..3 | reverse | join ,; reverse 1 2 | join ,"),
        "1,2\n0\n1\n1,2,3\n3\n2,3\n0\n3\n2\n0\n3,2,1\n2,1\n"
    );
    assert!(fails("1..3 | first -1").contains("first: needs how many, not '-1'"));
    assert!(fails("1..3 | last x").contains("last: needs how many, not 'x'"));
    assert!(fails("1..3 | skip x").contains("skip: needs how many, not 'x'"));
}

#[test]
fn sum_min_max_add_up_and_compare_numbers_or_fields() {
    assert_eq!(
        ok("sum 1 2; sum; [null, 2] | sum; [9223372036854775807, 1] | sum; [{v: 3}, {v: 1}] | min --by v; [{v: 3}, {v: 1}] | max --property v; min; [1.5, 2] | max; [\"3\", 20] | min"),
        "3\n0\n2\n9223372036854776000\n1\n3\n2\n3\n"
    );
    assert!(fails("[1, \"x\"] | sum").contains("sum: 'x' isn't a number"));
    assert!(fails("[1, \"x\"] | min").contains("min: 'x' isn't a number"));
    assert!(fails("sum --nothing").contains("sum: no flag --nothing"));
}

#[test]
fn get_reads_each_items_field_and_says_when_one_has_none() {
    assert_eq!(ok("[{a: 1}, {a: 2}] | get a | join ,; get a; [{a: [1, 2]}] | get a | count"), "1,2\n1\n");
    assert!(fails("[1] | get").contains("get: needs a field"));
    assert!(fails("[{a: 1}, 5] | get a").contains("get: a "));
    assert!(fails("[{a: 1}, 5] | get a").contains("has no field 'a'"));
}

#[test]
fn range_counts_up_or_down_and_keeps_to_a_size() {
    assert_eq!(ok("range 1 3 | join ,; range 2 2; range --down 1 3 | count; range -2 0 | join ,"), "1,2,3\n2\n0\n-2,-1,0\n");
    assert!(fails("range 1").contains("range: needs two whole numbers"));
    assert!(fails("range a b").contains("range: needs two whole numbers"));
    assert!(fails("range 0 10000001").contains("range: can make at most 10000000 numbers"));
}

#[test]
fn range_of_the_widest_whole_numbers_says_its_too_many() {
    // (The difference of these overflows a whole number: it once panicked)
    assert!(fails("range -9223372036854775808 9223372036854775807").contains("range: can make at most 10000000 numbers"));
}

#[test]
fn measure_and_list() {
    assert_eq!(out("let m = ([{n: 2}, {n: 4}] | measure --by n); $m.count; $m.Sum; $m.average; $m.maximum; (null | measure).count"), "2\n6\n3\n4\n0\n");
    assert_eq!(out("let one = (echo a | list); $one.count; $one[0]; (list).count; let many = (list 1 2); $many[1]"), "1\na\n0\n2\n");
}

#[test]
fn measure_counts_what_isnt_a_number_and_averages_to_fractions() {
    assert_eq!(ok("let m = ([1, 2, \"x\"] | measure); echo $m.count $m.sum $m.average $m.minimum; let e = (measure); echo $e.count ($e.sum == null) ($e.maximum == null); (measure 1 2 4).average"), "3 3 1.5 1\n0 true true\n2.3333333333333335\n");
}

/// Proxy Terminal's own scripts keep nulls in a list for measure, pick, group and unique, pipe nothing for a variable
/// holding null, and give every statistic unless some are named (a PowerShell script's translation differs).
#[test]
fn proxsh_scripts_keep_their_nulls_and_measure_names_statistics() {
    assert_eq!(out("([1, null, 2] | measure).count; ([1, null] | unique | count); ([null, 1] | group | count); let x = null; $x | each { \"got\" }; \"end\""), "3\n2\n2\nend\n");
    assert_eq!(out("let m = ([1, 2] | measure --sum); $m.sum; $m.average == null; ([] | measure --sum).sum; ([] | measure).sum == null; ([1, 2] | measure).average"), "3\ntrue\n0\ntrue\n1.5\n");
}

#[test]
fn conversions_and_rounding() {
    assert_eq!(out("int \"42\"; int 2.5; int 3.5; float 2; str 5; bool \"\"; round 2.675 2; round 7.5"), "42\n2\n4\n2\n5\nfalse\n2.67\n8\n");
    assert_eq!(out("math floor 2.7; math ceiling 2.1; math abs -3; math max 1 5 3; range 3 1 | join ,"), "2\n3\n3\n5\n3,2,1\n");
    assert_eq!(out("range --up 3 1 | count; range --down 3 1 | join ,; range --up 1 2 | join ,"), "0\n3,2,1\n1,2\n");
    let (_, err, _) = run(&temp_dir("list"), "int abc");
    assert!(err.contains("int: 'abc' isn't a number"), "{err}");
}

#[test]
fn conversions_take_input_null_and_empty_text() {
    assert_eq!(ok("int (null); int ' '; int -2.5; [\"7\", 1.4] | int | join ,; float (null); float '1.5'; [1] | float; str (null) | len; [true] | str; bool (1 - 1); bool (null); bool x; [[], [1]] | bool | join ,"), "0\n0\n-2\n7,1\n0\n1.5\n1\n0\ntrue\nfalse\nfalse\ntrue\nfalse,true\n");
    assert!(fails("int").contains("int: needs a value"));
    assert!(fails("float x").contains("float: 'x' isn't a number"));
    assert!(fails("str").contains("str: needs a value"));
    assert!(fails("bool").contains("bool: needs a value"));
}

#[test]
fn int_of_a_number_too_large_for_a_whole_number_fails() {
    // (It once gave the largest whole number instead)
    assert!(fails("int 1e30").contains("int: '1e30' is too large for a whole number"));
    assert!(fails("int -1e30").contains("int: '-1e30' is too large for a whole number"));
}

/// A whole number of a .NET type: one out of the type's range is refused, as PowerShell's cast refuses it.
#[test]
fn int_of_a_dotnet_type_holds_only_what_the_type_holds() {
    assert_eq!(ok("int --of byte 255; int --of SByte -128; [\"7\", 1.4] | int --of uint16 | join ,; int --of int64 -5; int --of int32 2147483647"), "255\n-128\n7,1\n-5\n2147483647\n");
    assert_eq!(fails("int --of byte 256"), "int: Cannot convert value \"256\" to type \"System.Byte\". Error: \"Value was either too large or too small for an unsigned byte.\"\n");
    assert!(fails("int --of uint32 -1").contains("too small for a UInt32"));
    assert!(fails("int --of nibble 1").contains("int: no whole number type 'nibble'"));
}

#[test]
fn round_takes_digits_as_an_argument_or_with_input() {
    assert_eq!(ok("round 2.5; round -2.5; round 1.23456 3; [1.25, 2.35] | round 1 | join ,; [0.5, 1.5] | round | join ,; round 5 2; round 1.5 -1; round 0.123456789012345678 20"), "2\n-2\n1.235\n1.2,2.4\n0,2\n5\n2\n0.123456789012346\n");
    assert!(fails("round").contains("round: needs a number"));
    assert!(fails("round a").contains("round: 'a' isn't a number"));
    assert!(fails("round 1 2 3").contains("round: needs a number"));
}

#[test]
fn math_works_out_every_function_it_names() {
    assert_eq!(
        ok("math floor -2.5; math ceiling ([1.1, 2]) | join ,; math abs 2.5; math min 3 -1 2; math max; math sqrt 16; math sqrt 2; math pow 2 10; math truncate -2.7; math log 1; math log10 1000; math exp 0; math sign -3; math sign 0; math sign 4.5; [4, 9] | math sqrt | join ,"),
        "-3\n2,2\n2.5\n-1\n4\n1.4142135623730951\n1024\n-2\n0\n3\n1\n-1\n0\n1\n2,3\n"
    );
    assert!(fails("math").contains("math: needs floor, ceiling, abs, min or max"));
    assert!(fails("math pow 2").contains("math: pow needs a number and its power"));
    assert!(fails("math floor x").contains("math: 'x' isn't a number"));
    assert!(fails("math cube 2").contains("math: no 'cube': floor, ceiling, abs, min, max, sqrt, pow, truncate, log, log10, exp or sign"));
}

#[test]
fn math_round_rounds_half_to_even_as_round_does() {
    // (It once rounded 2.5 away from zero, unlike round and [math]::Round)
    assert_eq!(ok("math round 2.5; math round 3.5; math round -2.5; math round 2.6"), "2\n4\n-2\n3\n");
}

#[test]
fn list_and_ignore() {
    assert_eq!(ok("[1, 2] | ignore; let l = ([] | list); $l.count; (list ([1, 2]) 3).count"), "0\n3\n");
}

#[test]
fn blocks_run_for_their_value_leave_the_commands_status_as_success() {
    // (The last item's block once set $?: a where whose last item was left out failed)
    assert_eq!(ok("[1, 0] | where { $it } | count; echo $?; [{n: 1}, {n: 0}] | sort --by { $it.n } | count; echo $?; [0] | pick {Name: \"x\", Expression: { $it }} | count; echo $?; [\"a\"] | where { exists $it } | count; echo $?"), "1\n0\n2\n0\n1\n0\n0\n0\n");
}

#[test]
fn unique_adjacent_leaves_out_only_repeats_in_a_row_as_get_unique_does() {
    assert_eq!(ok("[1, 1, 2, 2, 1, \"a\", \"A\", \"a\"] | unique --adjacent | join ,"), "1,2,1,a,A,a\n");
    assert_eq!(ok("[\"a\", \"A\", \"b\"] | unique --adjacent -i | join ,; [1, \"1\", 1.0, 2] | unique --adjacent | join ,"), "a,b\n1,2\n");
    assert_eq!(ok("[1, 2, \"x\", \"y\", 3] | unique --adjacent --on-type | join ,; [1, \"1\"] | unique --adjacent --as-string | count"), "1,x,3\n1\n");
    assert_eq!(ok("[null, null, 1] | unique --adjacent | count"), "3\n");
}
