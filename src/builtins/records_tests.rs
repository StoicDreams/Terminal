//! The tests of the records commands.

use crate::builtins::testkit::{fails, ok};
use crate::testing::{run, temp_dir};

#[test]
fn records_group_and_go_to_csv_and_back() {
    let dir = temp_dir("records");
    let (out, err, _) = run(
        &dir,
        "let rows = [{Name: \"a\", Kind: \"x\"}, {Name: \"b, c\", Kind: \"X\"}, {Name: \"say \\\"hi\\\"\", Kind: \"y\"}]\n$rows | to-csv --path rows.csv\nlet back = (from-csv --path rows.csv)\necho $back[1].Name $back[2].Name\n$rows | group --by Kind | each { \"$($it.Name)=$($it.Count)\" }\n($rows[0] | members | get Name) | join ,\n(map-of (\"k\" + 1) 2).k1",
    );
    assert_eq!(err, "");
    assert_eq!(std::fs::read_to_string(dir.join("rows.csv")).unwrap(), "\"Name\",\"Kind\"\n\"a\",\"x\"\n\"b, c\",\"X\"\n\"say \"\"hi\"\"\",\"y\"\n");
    assert_eq!(out, "b, c say \"hi\"\nx=2\ny=1\nName,Kind\n2\n");
}

#[test]
fn group_by_fields_blocks_or_the_values_themselves() {
    assert_eq!(
        ok("[\"a\", \"b\", \"A\"] | group | each { \"$($it.Name)=$($it.Count)\" }; [\"a\", \"A\"] | group --case-sensitive | count; [1, 2, 3, 4] | group --by { $it % 2 } | get Name | join ,; [{a: 1, b: 2}, {a: 1, b: 2}] | group --by ([\"a\", \"b\"]) | get Name; [1] | group --no-element | to-json --compress; group | count"),
        "a=2\nb=1\n2\n1,0\n1, 2\n{\"Count\":1,\"Name\":\"1\"}\n0\n"
    );
    assert!(fails("[1] | group --by { throw 'bad key' }").contains("bad key"));
}

#[test]
fn group_counts_names_differing_only_in_case_as_one_beyond_ascii() {
    // (Only ASCII letters' case was once ignored, so É and é made two groups)
    assert_eq!(ok("[\"É\", \"é\"] | group | count"), "1\n");
}

#[test]
fn members_name_a_maps_and_a_files_fields_once_each() {
    let dir = temp_dir("members");
    std::fs::write(dir.join("f.txt"), "").unwrap();
    let (out, err, _) = run(&dir, "members (stat f.txt) | get Name | join ,; [{a: 1}, {a: 2, b: \"x\"}] | members | each { $it.Definition }; (members {a: 1}).MemberType; members 5 | count");
    assert_eq!(err, "");
    assert_eq!(out, "Name,FullName,Extension,Length,LastWriteTime,DirectoryName\nint a=1\ntext b=x\nNoteProperty\n0\n");
}

#[test]
fn from_csv_reads_text_input_headers_delimiters_and_quoted_line_ends() {
    assert_eq!(
        ok("let rows = (from-csv \"#TYPE x\\nName;Size\\n\\\"a;b\\\";1\\n\\n\\\"multi\\nline\\\";2\\nshort\" -d ';'); $rows.count; $rows[0].Name; $rows[1].Name; $rows[2].Size == null"),
        "3\na;b\nmulti\nline\ntrue\n"
    );
    assert_eq!(ok("[\"x,y\", \"1,2\"] | from-csv | to-json --compress; from-csv --header ([\"p\", \"q\"]) '3,4' | to-json --compress; from-csv '' | count; from-csv \"\\u{feff}k\\nv\" | get k; (from-csv \"h\\n\\\"open\").h"), "{\"x\":\"1\",\"y\":\"2\"}\n{\"p\":\"3\",\"q\":\"4\"}\n0\nv\nopen\n");
    assert!(fails("from-csv --path missing.csv").contains("from-csv: "));
}

#[test]
fn to_csv_writes_records_values_delimiters_and_files() {
    let dir = temp_dir("to-csv");
    let (out, err, code) = run(
        &dir,
        "[{a: 1, b: \"x\"}, {a: 2}] | to-csv -d ';'; [{a: 1}] | to-csv --no-header; [\"plain\"] | to-csv; to-csv; [{a: 1}] | to-csv --path out.csv; [{a: 2}] | to-csv --path out.csv -a; [] | to-csv --path empty.csv; [] | to-csv --path out.csv -a; [{n: 1}] | to-csv --path new.csv --append",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("\"a\";\"b\"\n\"1\";\"x\"\n\"2\";\n\"1\"\n\"Value\"\n\"plain\"\n", "", 0));
    assert_eq!(std::fs::read_to_string(dir.join("out.csv")).unwrap(), "\"a\"\n\"1\"\n\"2\"\n");
    assert_eq!(std::fs::read_to_string(dir.join("empty.csv")).unwrap(), "");
    assert_eq!(std::fs::read_to_string(dir.join("new.csv")).unwrap(), "\"n\"\n\"1\"\n");
    assert!(fails("[{a: 1}] | to-csv --path no/folder/x.csv").contains("to-csv: "));
    assert!(fails("[] | to-csv --path no/folder/x.csv").contains("to-csv: "));
}

#[test]
fn object_and_map_of_make_maps() {
    assert_eq!(ok("object {a: 1} | to-json --compress; [{b: 2}, 3] | object | count; (map-of a 1 b 2).b; echo (map-of).count"), "{\"a\":1}\n2\n2\n0\n");
    assert!(fails("map-of a").contains("map-of: needs a value for each key"));
}

#[test]
fn group_by_a_block_succeeds_whatever_its_last_value() {
    // (The last item's block once set $?, so a group by a block giving 0 failed)
    assert_eq!(ok("[2] | group --by { $it % 2 } | count; echo $?"), "1\n0\n");
}
