//! The tests of the commands for PowerShell's portable cmdlets.

use super::*;
use crate::builtins::testkit::{fails, ok, run_on};
use crate::system::played::Played;
use crate::testing::{programs, run, temp_dir};

/// PowerShell's way of showing values, without colors.
fn plain() -> crate::ps_format::Formatting {
    let mut format = crate::ps_format::Formatting::default();
    format.plain = true;
    format
}

/// A script's output on a played computer, in a new folder: it must say nothing on the errors.
fn on(played: Played, script: &str) -> String {
    let (out, err, _, _) = run_on(&temp_dir("portable"), played, script);
    assert_eq!(err, "", "{script}");
    out
}

#[test]
fn variables_are_read_set_made_and_cleared_by_their_powershell_names() {
    assert_eq!(ok("ps-var set Count 3; echo $count; ps-var get --value-only COUNT"), "3\n3\n");
    assert_eq!(ok("let a = 1; let ab = 2; let b = 3; ps-var get --value-only 'a*'"), "1\n2\n");
    assert_eq!(ok("let it = 1; ps-var set it 5; echo $ps_it; ps-var get --value-only LastExitCode"), "5\n0\n");
    assert_eq!(ok("let v = (ps-var get x 2> /dev/null); ps-var new x 1; ps-var new --force x 2; echo $x; ps-var clear x; echo ($x == null)"), "2\ntrue\n");
    assert_eq!(ok("let o = (ps-var set --passthru n 4); echo $o.Name $o.Value; let c = (ps-var clear --passthru n); echo $c.Name ($c.Value == null)"), "n 4\nn true\n");
    assert_eq!(fails("ps-var get missing"), "ps-var: Cannot find a variable with the name 'missing'.\n");
    assert_eq!(fails("let x = 1; ps-var new x 2"), "ps-var: A variable with name 'x' already exists.\n");
    assert_eq!(fails("ps-var get --scope Parent x"), "ps-var: no scope 'Parent' (Global, Script or Local)\n");
    assert_eq!(fails("ps-var set"), "ps-var: needs a variable's name\n");
    assert_eq!(fails("ps-var drop x"), "ps-var: no action 'drop' (get, set, new or clear)\n");
    // (A function's variable is its own; Global's is the outermost's, and only Global's is read with --scope Global)
    assert_eq!(ok("let g = 1; fn f() { ps-var set g 2; ps-var set --scope Global h 3; ps-var get --value-only --scope Global g; ps-var new k 4; echo $g $k }; f; echo $g $h"), "1\n2 4\n1 3\n");
}

#[test]
fn tee_passes_its_input_on_and_keeps_it() {
    let dir = temp_dir("tee");
    let (out, err, _) = run(&dir, "[1, 2] | tee --var kept t.txt | each { $it * 10 }; $kept | join \" \"; \"x\" | tee -a t.txt | ignore; \"one\" | tee --var single | ignore; echo $single");
    assert_eq!((out.as_str(), err.as_str()), ("10\n20\n1 2\none\n", ""));
    assert_eq!(std::fs::read_to_string(dir.join("t.txt")).unwrap(), "1\n2\nx\n");
    assert!(fails("\"a\" | tee nowhere/x.txt").starts_with("tee: nowhere/x.txt: "));
}

#[test]
fn compare_says_what_is_in_one_list_and_not_the_other() {
    let shown = "| each { \"$($it.InputObject)$($it.SideIndicator)\" } | join ,";
    assert_eq!(ok(&format!("compare ([\"a\", \"b\", \"c\"]) ([\"b\", \"c\", \"d\"]) {shown}")), "d=>,a<=\n");
    assert_eq!(ok(&format!("compare --include-equal ([\"a\", \"B\"]) ([\"b\", \"e\"]) {shown}")), "B==,e=>,a<=\n");
    assert_eq!(ok(&format!("compare -c ([\"a\", \"B\"]) ([\"b\", \"e\"]) {shown}")), "b=>,e=>,a<=,B<=\n");
    assert_eq!(ok(&format!("compare --exclude-different ([\"a\", \"b\"]) ([\"b\", \"c\"]) {shown}")), "b==\n");
    assert_eq!(ok(&format!("compare --sync 1 ([1, 2, 3, 4]) ([4, 3, 2, 1]) {shown}")), "4=>,1<=,1=>,4<=\n");
    assert_eq!(ok(&format!("[1, 2] | compare ([2, 3]) {shown}")), "1=>,3<=\n");
    assert_eq!(ok("compare --property N ([{N: 1, V: \"a\"}, {N: 2, V: \"b\"}]) ([{N: 1, V: \"z\"}]) | each { \"$($it.N)$($it.SideIndicator)\" }"), "2<=\n");
    assert_eq!(ok("compare --passthru --property N ([{N: 2, V: \"b\"}]) ([]) | each { \"$($it.V)$($it.SideIndicator)\" }\ncompare --passthru ([\"x\"]) ([])"), "b<=\nx\n");
    assert_eq!(fails("compare"), "compare: needs the reference list\n");
}

#[test]
fn string_data_is_read_as_a_hashtable() {
    assert_eq!(ok("let h = (from-string-data \"a = 1\\n# no\\n\\n b = two words \\nc=x=y\\nd = \\\\x41\\\\u0042\\\\n\\\\z\")\necho $h.a $h.b $h.c $h.d"), "1 two words x=y AB\nz\n");
    assert_eq!(ok("[\"x = 1\", \"y: 2\"] | from-string-data -d \":\" 2> /dev/null | each { $it.y }"), "");
    assert_eq!(ok("(from-string-data -d \":\" \"k: v\").k"), "v\n");
    assert_eq!(fails("from-string-data \"a = 1\\nA = 2\""), "from-string-data: Data item 'A' in line 'A = 2' is already defined. \n");
    assert_eq!(fails("from-string-data novalue"), "from-string-data: Data line 'novalue' is not in 'name=value' format. \n");
}

#[test]
fn json_is_valid_only_as_written_in_its_standard() {
    for valid in ["{}", "[]", "\"x\"", " {\"a\" : [1, -2.5e+3, 0, null, true, false, \"\\u00e9\\n\"]} ", "0.5", "-0"] {
        assert!(json_valid(valid), "{valid}");
    }
    for invalid in ["", "{", "{\"a\":}", "{'a': 1}", "{\"a\": 1,}", "[1,]", "01", "1.", ".5", "1e", "nan", "\"\\x\"", "\"a\nb\"", "{\"a\": 1} {}", "// c\n{}", "{1: 2}"] {
        assert!(!json_valid(invalid), "{invalid}");
    }
    assert_eq!(run(&temp_dir("json"), "test-json '{\"a\": 1}'; [\"[1]\", \"[\"] | test-json 2> /dev/null").0, "true\ntrue\nfalse\n");
    assert_eq!(fails("test-json '{'"), "test-json: Cannot parse the JSON.\n");
    assert_eq!(fails("test-json ''"), "test-json: Cannot bind argument to parameter 'Json' because it is an empty string.\n");
    let dir = temp_dir("json");
    std::fs::write(dir.join("a.json"), "{\"x\": true}").unwrap();
    let (out, err, _) = run(&dir, "test-json --path a.json; test-json --path missing.json");
    assert_eq!(out, "true\n");
    assert!(err.starts_with("test-json: Cannot find path '") && err.ends_with("missing.json' because it does not exist.\n"), "{err}");
    // (Stopping at the error, it puts out nothing)
    assert_eq!(ok("try { with-stop { test-json '{' } } catch { echo caught }"), "caught\n");
}

#[test]
fn uptime_is_the_computers() {
    // (The played computer: on a day, 2 hours, 3 minutes and 4.5 seconds, its clock 2026-03-05 14:07:09.250 UTC)
    assert_eq!(on(programs(), "let u = (uptime); echo $u.Days $u.Hours $u.Minutes $u.Seconds $u.Milliseconds"), "1 2 3 4 500\n");
    assert_eq!(on(programs(), "(uptime --since) | date -u --format 'yyyy-MM-dd HH:mm:ss.fff'"), "2026-03-04 12:04:04.750\n");
    let mut refusing = programs();
    refusing.refusing = Some("not allowed");
    let (_, err, code, _) = run_on(&temp_dir("uptime"), refusing, "uptime");
    assert_eq!((err.as_str(), code), ("uptime: not allowed\n", 1));
}

#[test]
fn truncate_empties_files_that_are_there() {
    let dir = temp_dir("truncate");
    std::fs::write(dir.join("a.txt"), "hello").unwrap();
    std::fs::create_dir(dir.join("sub")).unwrap();
    let (_, err, code) = run(&dir, "truncate a.txt; truncate missing.txt; truncate sub");
    assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"");
    assert_eq!(code, 1);
    let folder = crate::value::path_text(&dir.join("sub"));
    assert_eq!(err, format!("truncate: Cannot find path '{}' because it does not exist.\ntruncate: Unable to clear content of '{folder}' because it is a folder.\n", crate::value::path_text(&dir.join("missing.txt"))));
}

#[test]
fn unblocking_refuses_on_linux_as_powershell_does() {
    let dir = temp_dir("unblock");
    std::fs::write(dir.join("a.zip"), "x").unwrap();
    let mut linux = programs();
    linux.os = "linux";
    let (_, err, code, _) = run_on(&dir, linux, "unblock a.zip");
    assert_eq!((err.as_str(), code), ("unblock: The cmdlet does not support Linux.\n", 1));
    let mut windows = programs();
    windows.os = "windows";
    let (_, err, _, _) = run_on(&dir, windows, "unblock missing.zip");
    assert!(err.starts_with("unblock: Cannot find path '") && err.ends_with("missing.zip' because it does not exist.\n"), "{err}");
    // (A file with no mark of where it came from is fine as it is)
    let mut mac = programs();
    mac.os = "macos";
    let (_, err, code, _) = run_on(&dir, mac, "unblock a.zip");
    assert_eq!((err.as_str(), code), ("", 0));
}

#[test]
fn verbs_are_powershells_approved_ones() {
    assert_eq!(ok("verbs | count; (verbs --verb get).Description; verbs --group Security | get Verb | join ,; verbs 'sy*' | get Group"), "100\nSpecifies an action that retrieves a resource\nBlock,Grant,Protect,Revoke,Unblock,Unprotect\nData\n");
}

#[test]
fn data_files_are_read_without_running_anything() {
    let dir = temp_dir("psd1");
    std::fs::write(dir.join("d.psd1"), "@{\n  # a comment\n  Name = 'app'; Count = -3; Ratio = 1.5; On = $true; None = $null\n  List = @('a', 'b'); Bare = 1, 2; Inner = @{ K = \"v\" }; 'Two words' = 2\n}").unwrap();
    std::fs::write(dir.join("dynamic.psd1"), "@{ A = $env:HOME }").unwrap();
    std::fs::write(dir.join("text.psd1"), "'just text'").unwrap();
    let (out, err, _) = run(&dir, "let d = (from-psd1 --path d.psd1)\necho $d.Name $d.Count $d.Ratio $d.On ($d.None == null) $d.List.Count $d.Bare $d.Inner.K $d[\"Two words\"]\nfrom-psd1 --path dynamic.psd1\nfrom-psd1 --path text.psd1\nfrom-psd1 --path missing.psd1\n(from-psd1 '@{ X = 1 }').X");
    assert_eq!(out, "app -3 1.5 true true 2 1 2 v 2\n1\n");
    let text = crate::value::path_text(&dir.join("text.psd1"));
    assert_eq!(
        err,
        format!("from-psd1: Cannot generate a PowerShell object for a ScriptBlock evaluating dynamic expressions. Dynamic expression: @{{ A = $env:HOME }}.\nfrom-psd1: The file '{text}' could not be parsed as a PowerShell Data File.\nfrom-psd1: Cannot find path 'missing.psd1' because it does not exist.\n")
    );
}

#[test]
fn localized_data_is_the_cultures_then_its_languages_then_the_folders() {
    let dir = temp_dir("localized");
    for (folder, text) in [("loc/en-US", "@{ S = 'en-US' }"), ("loc/en", "@{ S = 'en' }"), ("loc", "@{ S = 'base' }")] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::write(dir.join(folder).join("A.psd1"), text).unwrap();
    }
    std::fs::write(dir.join("loc/en/B.psd1"), "@{ S = 'en' }").unwrap();
    std::fs::write(dir.join("loc/C.psd1"), "@{ S = 'base' }").unwrap();
    let (out, err, _) = run(&dir, "(from-psd1 --localized --dir loc --file A).S\n(from-psd1 --localized --dir loc --file B.psd1).S\n(from-psd1 --localized --dir loc --file C --culture de-DE).S\nfrom-psd1 --localized --dir loc --file D\nfrom-psd1 --localized --dir loc");
    assert_eq!(out, "en-US\nen\nbase\n");
    let culture = crate::value::path_text(&dir.join("loc").join("en-US"));
    assert_eq!(err, format!("from-psd1: Cannot find the PowerShell data file 'D.psd1' in directory '{culture}', or in any parent culture directories.\nfrom-psd1: --localized needs --file\n"));
}

#[test]
fn aliases_are_powershells_and_the_scripts() {
    assert_eq!(ok("(ps-alias get gci).Definition; ps-alias get --definition Get-ChildItem | get Name | join ,; ps-alias get 'gc?' --exclude gcm | get Name | join ,"), "Get-ChildItem\ndir,gci\ngci,gcs\n");
    assert_eq!(ok("ps-alias set np notepad; (ps-alias get np).Definition; ps-alias set np vim; (ps-alias get np).DisplayName; ps-alias remove np; ps-alias get np 2> /dev/null; echo gone"), "notepad\nnp -> vim\ngone\n");
    assert_eq!(fails("ps-alias new gal x"), "ps-alias: The alias is not allowed, because an alias with the name 'gal' already exists.\n");
    assert_eq!(fails("ps-alias set gal x"), "ps-alias: Alias is not writeable because alias gal is read-only or constant and cannot be written to.\n");
    assert_eq!(fails("ps-alias set cd x"), "ps-alias: The AllScope option cannot be removed from the alias 'cd'.\n");
    assert_eq!(fails("ps-alias remove gal"), "ps-alias: Alias was not removed because alias gal is constant or read-only.\n");
    assert_eq!(fails("ps-alias remove nothing"), "ps-alias: This command cannot find a matching alias because an alias with the name 'nothing' does not exist.\n");
    assert_eq!(ok("ps-alias remove --force gal; ps-alias get gal 2> /dev/null; ps-alias set --force --option ReadOnly gl x; (ps-alias get gl).Options; ps-alias set --option AllScope cd y; (ps-alias get cd).Definition"), "ReadOnly\ny\n");
    assert_eq!(fails("ps-alias rename x"), "ps-alias: no action 'rename' (get, set, new, remove, export or import)\n");
}

#[test]
fn aliases_are_exported_in_utf16_and_imported_back() {
    let dir = temp_dir("aliases");
    let (out, err, _) = run(&dir, "ps-alias set np notepad\nps-alias export --name np a.csv\nps-alias export --as-script -a --name cd a.csv\nps-alias remove np\nps-alias import a.csv 2> /dev/null\nps-alias import --force a.csv\n(ps-alias get np).Definition\nps-alias import missing.csv");
    assert_eq!(out, "notepad\n");
    assert!(err.starts_with("ps-alias: Cannot find path '"), "{err}");
    let bytes = std::fs::read(dir.join("a.csv")).unwrap();
    assert_eq!(&bytes[..2], [0xff, 0xfe]);
    let text = read_text_file(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "# Alias File");
    assert!(lines[2].starts_with("# Date/Time : Thursday, March 5, 2026 1:07:09"), "{}", lines[2]);
    assert_eq!(lines[3], "# Computer : played-host");
    assert_eq!(lines[4..], ["\"np\",\"notepad\",\"\",\"None\"", "# Alias File", "# Exported by : ", lines[7], "# Computer : played-host", "set-alias -Name:\"cd\" -Value:\"Set-Location\" -Description:\"\" -Option:\"AllScope\""]);
}

#[test]
fn text_files_are_read_in_utf16_or_utf8() {
    assert_eq!(read_text_file(&[0xff, 0xfe, b'h', 0, b'i', 0]), "hi");
    assert_eq!(read_text_file(&[0xfe, 0xff, 0, b'h', 0, b'i']), "hi");
    assert_eq!(read_text_file(&[0xef, 0xbb, 0xbf, b'h', b'i']), "hi");
    assert_eq!(read_text_file(b"hi"), "hi");
}

#[test]
fn the_host_is_powershells_console() {
    assert_eq!(ok("let h = (ps-host); echo $h.Name $h.Version.Major $h.CurrentCulture.Name $h.UI.RawUI.WindowTitle ($h.UI.RawUI.WindowSize.Width > 0); (ps-host).InstanceId == $h.InstanceId"), "ConsoleHost 7 en-US Proxy Terminal true\ntrue\n");
}

#[test]
fn bytes_are_shown_in_rows_of_sixteen() {
    assert_eq!(ok("let rows = (\"x\" * 20 | hex); echo $rows.Count $rows[1].Offset $rows[1].HexOffset $rows[0].Label.Length"), "2 16 0000000000000010 33\n");
    assert_eq!(ok("(hex ([0, 1, 9, 32, 126, 127, 160, 255])).Ascii"), " \u{fffd}\u{fffd} ~\u{fffd}\u{a0}\u{ff}\n");
    assert_eq!(ok("(hex -e unicode \"ab\").HexBytes; (hex -e bigendianunicode \"a\").HexBytes; (hex -e ascii \"é\").HexBytes; (hex -e utf32 \"a\").HexBytes; (hex (255)).HexBytes; (hex (5000000000)).HexBytes; (hex (1.5)).HexBytes"), "61 00 62 00\n00 61\n3F\n61 00 00 00\nFF 00 00 00\n00 F2 05 2A 01 00 00 00\n00 00 00 00 00 00 F8 3F\n");
    assert_eq!(ok("(hex --offset 2 --count 3 \"abcdefgh\").Ascii; (hex --offset 20 \"abc\") | count"), "cde\n0\n");
    assert_eq!(fails("hex ([1, \"a\"])"), "hex: Cannot convert input of type 'System.Object[]' to hexadecimal. To view the hexadecimal formatting of its string representation, pipe it to the Out-String cmdlet before piping it to Format-Hex.\n");
    assert_eq!(fails("hex -e utf7 \"a\""), "hex: no encoding 'utf7' (UTF8, ASCII, Unicode, BigEndianUnicode or UTF32)\n");
    let dir = temp_dir("hex");
    std::fs::write(dir.join("f.bin"), b"abc").unwrap();
    let (out, _, _) = run(&dir, "let r = (hex --path f.bin); echo $r.Ascii ($r.Label == $r.Path)");
    assert_eq!(out, "abc true\n");
}

/// The files and folders below a folder, with their contents, as `path:text` (folders ending in `/`).
fn tree(dir: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                found.push(format!("{name}/"));
                stack.push(path);
            } else {
                found.push(format!("{name}:{}", std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn folders_are_zipped_and_unzipped_as_compress_archive_does() {
    let dir = temp_dir("zip");
    std::fs::create_dir_all(dir.join("src/inner")).unwrap();
    std::fs::create_dir_all(dir.join("src/empty")).unwrap();
    std::fs::write(dir.join("src/a.txt"), "alpha").unwrap();
    std::fs::write(dir.join("src/inner/b.txt"), "b".repeat(500)).unwrap();
    let (out, err, _) = run(&dir, "zip out src\nunzip out.zip x\nzip --store files src/a.txt src/inner\nunzip --passthru files.zip y | get name | join ,\nls src/a.txt | zip --update out.zip\nunzip out.zip z");
    assert_eq!((out.as_str(), err.as_str()), ("inner,b.txt,a.txt\n", ""));
    assert_eq!(tree(&dir.join("x")), ["src/", "src/a.txt:alpha", "src/empty/", "src/inner/", format!("src/inner/b.txt:{}", "b".repeat(500)).as_str()]);
    assert_eq!(tree(&dir.join("y")), ["a.txt:alpha", "inner/", format!("inner/b.txt:{}", "b".repeat(500)).as_str()]);
    let entries: Vec<String> = crate::builtins::zip::read(&std::fs::read(dir.join("out.zip")).unwrap()).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(entries, ["src/empty/", "src/a.txt", "src/inner/b.txt", "a.txt"]);
    assert!(tree(&dir.join("z")).contains(&"a.txt:alpha".to_string()));
}

#[test]
fn zipping_and_unzipping_refuse_what_powershell_refuses() {
    let dir = temp_dir("zip-refused");
    std::fs::write(dir.join("a.txt"), "a").unwrap();
    std::fs::create_dir(dir.join("empty")).unwrap();
    let (_, err, _) = run(&dir, "zip out.zip a.txt\nzip out.zip a.txt\nzip m.zip missing.txt\nzip e.zip empty\nunzip out.zip x\nunzip out.zip x\nunzip missing.zip\nunzip a.txt q");
    let zip = crate::value::path_text(&dir.join("out.zip"));
    let file = crate::value::path_text(&dir.join("x").join("a.txt"));
    assert_eq!(
        err,
        format!(
            "zip: The archive file {zip} already exists. Use the -Update parameter to update the existing archive file or use the -Force parameter to overwrite the existing archive file.\n\
             zip: The path 'missing.txt' either does not exist or is not a valid file system path.\n\
             zip: There are no files or folders to put in the archive.\n\
             unzip: Failed to create file '{file}' while expanding the archive file '{zip}' contents as the file '{file}' already exists. Use the -Force parameter if you want to overwrite the existing directory '{file}' contents when expanding the archive file.\n\
             unzip: The path 'missing.zip' either does not exist or is not a valid file system path.\n\
             unzip: {} can't be read: it isn't a zip\n",
            crate::value::path_text(&dir.join("a.txt"))
        )
    );
    // (A file named to land outside the folder is refused before anything is written)
    let entries = vec![crate::builtins::zip::Entry { name: "../evil.txt".into(), data: b"x".to_vec(), modified: 0 }];
    std::fs::write(dir.join("evil.zip"), crate::builtins::zip::write(&entries, false).unwrap()).unwrap();
    let (_, err, _) = run(&dir, "unzip evil.zip out");
    assert_eq!(err, "unzip: The archive entry '../evil.txt' would be extracted outside the destination folder.\n");
    assert!(!dir.join("evil.txt").exists());
}

/// A played computer whose `ping` answers as Linux's does, for any host but `nowhere`.
fn pinging(os: &'static str) -> Played {
    let mut played = programs().with("ping", move |spawn, _, out, _| {
        let host = spawn.args.last().cloned().unwrap_or_default();
        if host == "nowhere" {
            return 1;
        }
        let _ = match os {
            "windows" => write!(out, "\r\nPinging {host} [127.0.0.1] with 32 bytes of data:\r\nReply from 127.0.0.1: bytes=32 time<1ms TTL=128\r\n"),
            _ => write!(out, "PING {host} (127.0.0.1) 32(60) bytes of data.\n40 bytes from 127.0.0.1: icmp_seq=1 ttl=64 time=12.6 ms\n"),
        };
        0
    });
    played.os = os;
    played.open_ports = vec!["localhost:443".into()];
    played
}

#[test]
fn hosts_are_pinged_as_test_connection_pings_them() {
    let rows = on(pinging("linux"), "ping-host --count 2 --delay 0 localhost | each { \"$($it.Ping) $($it.Source) $($it.Destination) $($it.Address) $($it.Latency) $($it.BufferSize) $($it.Status)\" }");
    assert_eq!(rows, "1 played-host localhost 127.0.0.1 13 32 Success\n2 played-host localhost 127.0.0.1 13 32 Success\n");
    assert_eq!(on(pinging("windows"), "(ping-host --count 1 localhost).Latency"), "0\n");
    assert_eq!(on(pinging("linux"), "ping-host --quiet --count 1 localhost nowhere; (ping-host --count 1 nowhere).Status"), "true\nfalse\nTimedOut\n");
    assert_eq!(on(pinging("linux"), "ping-host --tcp-port 443 localhost nowhere"), "true\nfalse\n");
    let played = pinging("macos");
    let (_, _, _, played) = run_on(&temp_dir("ping"), played, "ping-host --count 1 --timeout 2 --buffer 64 --ipv4 host");
    assert_eq!(played.calls().last().unwrap().args, ["-c", "1", "-t", "2", "-s", "64", "-4", "host"]);
    let (_, err, _, _) = run_on(&temp_dir("ping"), programs(), "ping-host x; ping-host");
    assert_eq!(err, "ping-host: needs the program ping, which isn't installed\nping-host: needs a host\n");
}

#[test]
fn ping_replies_are_read_as_each_computer_writes_them() {
    assert_eq!(ping_reply("linux", "PING a (::1) 56 data bytes\n64 bytes from a: icmp_seq=1 ttl=64 time=0.031 ms\n"), (Some("::1".into()), Some(0)));
    assert_eq!(ping_reply("windows", "Pinging 10.0.0.1 with 32 bytes of data:\nReply from 10.0.0.1: bytes=32 time=21ms TTL=57\n"), (Some("10.0.0.1".into()), Some(21)));
    assert_eq!(ping_reply("linux", "PING a (10.0.0.9) 56(84) bytes of data.\n"), (Some("10.0.0.9".into()), None));
}

/// Test-Connection's rows as PowerShell shows them, `pwsh -File` writing them plain.
#[test]
fn pings_are_shown_as_powershell_shows_them() {
    let was = crate::value::set_powershell_text(true);
    let mut format = plain();
    let mut row = Map::new();
    for (k, v) in [("Ping", Value::Int(1)), ("Source", Value::from("Wyrdloom64")), ("Destination", Value::from("127.0.0.1")), ("Address", Value::from("127.0.0.1")), ("Latency", Value::Int(0)), ("BufferSize", Value::Int(32)), ("Status", Value::from("Success")), ("PSView", Value::from("ping"))] {
        row.insert(k, v);
    }
    let mut lines = format.lines(&Value::Map(row.clone()));
    row.insert("Ping", Value::Int(2));
    lines.extend(format.lines(&Value::Map(row)));
    crate::value::set_powershell_text(was);
    assert_eq!(
        lines.join("\n") + "\n",
        "\n   Destination: 127.0.0.1\n\nPing Source           Address                   Latency BufferSize Status\n                                                   (ms)        (B)\n---- ------           -------                   ------- ---------- ------\n   1 Wyrdloom64       127.0.0.1                       0         32 Success\n   2 Wyrdloom64       127.0.0.1                       0         32 Success\n"
    );
}

#[test]
fn objects_are_written_as_html_tables_and_lists() {
    assert_eq!(ok("[{N: \"a<b\", S: 1}, {N: \"c\", S: null}] | to-html --fragment | join \"|\""), "<table>|<colgroup><col/><col/></colgroup>|<tr><th>N</th><th>S</th></tr>|<tr><td>a&lt;b</td><td>1</td></tr>|<tr><td>c</td><td></td></tr>|</table>\n");
    assert_eq!(ok("{N: [1, 2], H: {T: 1}} | to-html --fragment --list | join \"|\""), "<table>|<tr><td>N:</td><td>System.Object[]</td></tr>|<tr><td>H:</td><td>System.Collections.Hashtable</td></tr>|</table>\n");
    assert_eq!(ok("[\"ab\", \"c\"] | to-html --fragment --property Length | join \"|\"; 7 | to-html --fragment | join \"|\""), "<table>|<colgroup><col/></colgroup>|<tr><th>Length</th></tr>|<tr><td>2</td></tr>|<tr><td>1</td></tr>|</table>\n<table>|</table>\n");
}

#[test]
fn secure_strings_keep_their_text_out_of_sight() {
    assert_eq!(ok("let s = (secure new \"p@ss\"); echo \"$s\" $s.Length; secure plain $s"), "System.Security.SecureString 4\np@ss\n");
    // (A played Linux keeps the text as its bytes, on Windows too, where it was once encrypted with Windows' DPAPI)
    assert_eq!(ok("secure save (secure new \"p@ss\")"), "7000400073007300\n");
    assert_eq!(ok("secure plain (secure read (secure save (secure new \"round trip\")))"), "round trip\n");
    assert_eq!(fails("secure read zz"), "secure: Input string was not in a correct format.\n");
    assert_eq!(fails("secure drop x"), "secure: no action 'drop' (new, read, plain or save)\n");
}

#[test]
fn credentials_are_asked_for_on_the_terminal() {
    assert_eq!(ok("let c = (credential --user bob --message \"Sign in\"); echo $c.UserName \"$($c.Password)\""), "\nPowerShell credential request\nSign in\nPassword for user bob: \nbob System.Security.SecureString\n");
    assert_eq!(ok("let c = (credential --title App) ; (credential --network $c).Domain == \"\""), "\nApp\nEnter your credentials.\nUser: Password for user : \ntrue\n");
    assert_eq!(ok("let c = {UserName: \"ann\", Password: (secure new \"pw\")}; (credential --network $c).Password"), "pw\n");
}

/// A credential and its password as PowerShell shows them (from pwsh's output for [pscredential]::new('bob', ...)).
#[test]
fn credentials_are_shown_as_powershell_shows_them() {
    let was = crate::value::set_powershell_text(true);
    let lines = plain().lines(&credential_object("bob", secure_string("p")));
    let secret = plain().lines(&secure_string("p"));
    crate::value::set_powershell_text(was);
    assert_eq!(lines, ["", "UserName                     Password", "--------                     --------", "bob      System.Security.SecureString"]);
    assert_eq!(secret, ["System.Security.SecureString"]);
}

#[test]
fn time_zones_are_icus_on_linux_and_macos() {
    let mut played = programs();
    played.time_zone = Some("Europe/Berlin".into());
    assert_eq!(on(played, "let z = (timezone); echo $z.Id $z.BaseUtcOffset $z.StandardName $z.SupportsDaylightSavingTime \"$z\""), "Europe/Berlin 01:00:00 Central European Standard Time true (UTC+01:00) Central European Time (Berlin)\n");
    assert_eq!(on(programs(), "export TZ=:Asia/Tokyo; (timezone).Id; (timezone --id UTC).DisplayName; timezone --list | count; timezone --name 'Japan*' | get Id"), "Asia/Tokyo\n(UTC) Coordinated Universal Time\n419\nAsia/Tokyo\n");
    let (_, err, _, _) = run_on(&temp_dir("tz"), programs(), "timezone --id america/chicago; timezone --name Nope");
    assert_eq!(err, "timezone: The time zone ID 'america/chicago' was not found on the local computer.\ntimezone: The time zone name 'Nope' was not found on the local computer.\n");
}

#[test]
fn time_zones_are_the_registrys_on_windows() {
    let mut played = programs().with("reg", |_, _, out, _| {
        let _ = write!(
            out,
            "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Time Zones\\Central Standard Time\r\n    Display    REG_SZ    (UTC-06:00) Central Time (US & Canada)\r\n    Dlt    REG_SZ    Central Daylight Time\r\n    Std    REG_SZ    Central Standard Time\r\n    TZI    REG_BINARY    6801000000000000C4FFFFFF00000B0000000100020000000000000000000300000002000200000000000000\r\n\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Time Zones\\UTC\r\n    Display    REG_SZ    (UTC) Coordinated Universal Time\r\n    Dlt    REG_SZ    Coordinated Universal Time\r\n    Std    REG_SZ    Coordinated Universal Time\r\n    TZI    REG_BINARY    00000000000000000000000000000000000000000000000000000000000000000000000000000000000000\r\n"
        );
        0
    });
    played.os = "windows";
    played.time_zone = Some("Central Standard Time".into());
    assert_eq!(on(played, "let z = (timezone); echo $z.Id $z.HasIanaId $z.BaseUtcOffset $z.DaylightName $z.SupportsDaylightSavingTime; (timezone --id utc).SupportsDaylightSavingTime"), "Central Standard Time false -06:00:00 Central Daylight Time true\nfalse\n");
}

#[test]
fn drives_are_the_disks_and_powershells_own() {
    assert_eq!(on(programs(), "psdrive | get Name | join ,; let r = (psdrive /); echo $r.Root $r.Used $r.Free $r[\"Used (GB)\"] $r[\"Free (GB)\"]; (psdrive --provider Environment).Name; psdrive 'T*' | get Root"), "/,Alias,Env,Function,Temp,Variable\n/ 3221225472 5368709120 3 5\nEnv\n/tmp-for-tests/\n");
    let mut windows = programs();
    windows.os = "windows";
    windows.drive_list = vec!["C:\\".into(), "D:\\".into()];
    assert_eq!(on(windows, "psdrive | get Name | join ,; (psdrive C).Root"), "C,D,Alias,Cert,Env,Function,HKCU,HKLM,Temp,Variable,WSMan\nC:\\\n");
    assert_eq!(fails("psdrive Q"), "psdrive: Cannot find drive. A drive with the name 'Q' does not exist.\n");
    // (The folder here from the drive's root, in a played folder, so it's on the played computer's drive)
    let location = |os: &'static str, cwd: &str, drive: &str| {
        let mut played = programs();
        played.os = os;
        played.drive_list = vec!["C:\\".into()];
        let (mut shell, out, err) = crate::testing::shell_in(std::path::Path::new(cwd), played);
        shell.run_source(&format!("(psdrive '{drive}').CurrentLocation"));
        assert_eq!(err.text(), "");
        out.text()
    };
    assert_eq!(location("linux", "/work/src", "/"), "work/src\n");
    assert_eq!(location("windows", "C:\\work\\src", "C"), "work\\src\n");
}

#[test]
fn clixml_is_written_and_read_back() {
    assert_eq!(ok("to-clixml \"text\""), "<Objs Version=\"1.1.0.1\" xmlns=\"http://schemas.microsoft.com/powershell/2004/04\">\n  <S>text</S>\n</Objs>\n");
    assert_eq!(ok("let back = (to-clixml --input ([1, {A: 2}]) | from-clixml); echo $back.Count $back[1].A"), "2 2\n");
    let dir = temp_dir("clixml");
    let (out, err, _) = run(&dir, "to-clixml --path d.xml 1 \"x\"; from-clixml --path d.xml | join ,; to-clixml --no-clobber --path d.xml 2; from-clixml '<Nope/>'; from-clixml --path missing.xml");
    assert_eq!(out, "1,x\n");
    assert!(err.starts_with("to-clixml: The file '") && err.contains("d.xml' already exists.\nfrom-clixml: the CLIXML can't be read: its root is <Nope>, not <Objs>\nfrom-clixml: Cannot find path '"), "{err}");
    assert!(std::fs::read_to_string(dir.join("d.xml")).unwrap().ends_with("</Objs>"));
}

#[test]
fn objects_are_written_as_powershells_xml() {
    assert_eq!(ok("to-xml --stream (1) | join \"|\""), "<?xml version=\"1.0\" encoding=\"utf-8\"?>|<Objects>|<Object Type=\"System.Int32\">1</Object>|</Objects>\n");
    assert_eq!(ok("to-xml --no-types --input ([true, 2.5])"), "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Objects>\n  <Object>\n    <Property>True</Property>\n    <Property>2.5</Property>\n  </Object>\n</Objects>\n");
}

#[test]
fn xml_is_searched_with_xpath() {
    let xml = "<a><b n=\"1\">one</b><b n=\"2\">two<c>x</c></b></a>";
    assert_eq!(ok(&format!("select-xml --xpath '//b' '{xml}' | each {{ \"$($it.Node.n)=$($it.Node.InnerText) $($it.Path) $($it.Pattern)\" }}")), "1=one InputStream //b\n2=twox InputStream //b\n");
    assert_eq!(ok(&format!("(select-xml --xpath '//@n' '{xml}').Node.Value | join ,; (select-xml --xpath '//b[2]' '{xml}').Node.c; (select-xml --xpath '/a' '{xml}').Node.b.Count")), "1,2\nx\n2\n");
    assert_eq!(fails(&format!("select-xml --xpath 'count(//b)' '{xml}'")), "select-xml: Expression must evaluate to a node-set.\n");
    assert_eq!(fails("select-xml --xpath '//b' '<a>'"), "select-xml: the XML can't be read: <a> isn't closed\n");
    assert_eq!(fails("select-xml '<a/>'"), "select-xml: needs --xpath\n");
}

#[test]
fn lists_are_updated_as_update_list_updates_them() {
    assert_eq!(ok("(update-list --add ([\"z\"]) --remove ([\"x\", \"q\"]) ([\"x\", \"y\", \"x\"])) | join ,; (update-list --replace ([1]) ([2, 3])) | join ,"), "y,x,z\n1\n");
}

#[test]
fn the_clock_is_set_only_by_an_administrator() {
    let mut admin = programs();
    admin.admin = true;
    assert_eq!(on(admin, "set-date (date --parse '2027-01-02 03:04:05') | date --format 'yyyy-MM-dd HH:mm:ss'; set-date --adjust (span --hours 1) | date --format HH; set-date --adjust 36000000000 | date --format HH"), "2027-01-02 03:04:05\n04\n05\n");
    assert_eq!(fails("set-date '2020-01-01'"), "set-date: Operation not permitted\n");
    assert_eq!(fails("set-date"), "set-date: needs a date or --adjust\n");
    assert_eq!(fails("set-date notadate"), "set-date: 'notadate' isn't a date\n");
}

/// A played computer whose curl takes an email, keeping what it was given in `sent.txt` (failing when the server is
/// `down`).
fn mailing() -> Played {
    programs().with("curl", |spawn, input, _, err| {
        let mut message = String::new();
        let _ = input.read_to_string(&mut message);
        let words = crate::testing::curl_words(&spawn.args);
        if words.iter().any(|a| a.contains("down")) {
            let _ = write!(err, "curl: (7) Failed to connect to down port 25");
            return 7;
        }
        // (What curl was given on its command line, then as it reads it)
        let _ = std::fs::write(spawn.cwd.join("sent.txt"), format!("{}\n{}\n{}", spawn.args.join(" "), words.join(" "), message.replace("\r\n", "\n")));
        0
    })
}

#[test]
fn emails_are_sent_through_curl() {
    let dir = temp_dir("mail");
    let (_, err, code, _) = run_on(&dir, mailing(), "mail --from a@b.c --to ([\"d@e.f\", \"g@h.i\"]) --cc j@k.l --bcc m@n.o --subject Hi --body 'Hello' --priority High --server smtp.x --port 587 --ssl --credential ({UserName: \"u\", Password: (secure new \"p\")})");
    assert_eq!((err.as_str(), code), ("", 0));
    let sent = std::fs::read_to_string(dir.join("sent.txt")).unwrap();
    let mut lines = sent.lines();
    // (The address and the sign-in in curl's config file, not on its command line, where every user can read them)
    let given = "--silent --show-error --mail-from <a@b.c> --mail-rcpt <d@e.f> --mail-rcpt <g@h.i> --mail-rcpt <j@k.l> --mail-rcpt <m@n.o> --ssl-reqd --upload-file -";
    let command_line = lines.next().unwrap();
    assert!(command_line.starts_with(&format!("{given} -K ")) && !command_line.contains("u:p") && !command_line.contains("smtp.x"), "{command_line}");
    let config = &command_line[given.len() + 4..];
    assert!(!std::path::Path::new(config).exists(), "{config}");
    assert_eq!(lines.next().unwrap(), format!("{given} --url smtp://smtp.x:587 --user u:p"));
    let message: Vec<&str> = lines.collect();
    assert_eq!(message[..5], ["MIME-Version: 1.0", "From: a@b.c", "To: d@e.f, g@h.i", "Cc: j@k.l", "X-Priority: 1"]);
    assert!(message.contains(&"Date: Thu, 05 Mar 2026 13:07:09 -0100"), "{message:?}");
    assert!(message.contains(&"Subject: Hi") && message.contains(&"Content-Type: text/plain; charset=utf-8") && message.contains(&"SGVsbG8="), "{message:?}");
    let dir = temp_dir("mail-attach");
    std::fs::write(dir.join("a.txt"), "attached").unwrap();
    let (_, err, _, _) = run_on(&dir, mailing(), "mail --from a@b.c --to d@e.f --body '<b>b</b>' --html --attach a.txt --server s");
    assert_eq!(err, "");
    let sent = std::fs::read_to_string(dir.join("sent.txt")).unwrap();
    assert!(sent.contains("Content-Type: multipart/mixed; boundary=") && sent.contains("Content-Type: text/html; charset=utf-8") && sent.contains("name=a.txt") && sent.contains("YXR0YWNoZWQ="), "{sent}");
    let (_, err, _, _) = run_on(&temp_dir("mail"), mailing(), "mail --from a --to b; mail --from a --to b --server down; mail --from a --to b --server s --attach missing.txt");
    assert!(err.starts_with("mail: The email cannot be sent because no SMTP server was specified. You must specify an SMTP server by using either the SmtpServer parameter or the $PSEmailServer variable.\nmail: (7) Failed to connect to down port 25\nmail: Could not find file '"), "{err}");
}

/// An archive whose file unpacks to far more than the size it gives (a zip bomb) was unpacked whole in memory before
/// anything was checked; now unzip writes no more than the size given, then fails leaving nothing of that file.
#[test]
fn unzip_stops_a_file_unpacking_to_more_than_its_size() {
    let dir = temp_dir("unzip-bomb");
    let entries = vec![
        crate::builtins::zip::Entry { name: "ok.txt".into(), data: b"fine".to_vec(), modified: 1_765_370_000 },
        crate::builtins::zip::Entry { name: "bomb.bin".into(), data: vec![0; 2_000_000], modified: 1_765_370_000 },
    ];
    let mut zip = crate::builtins::zip::write(&entries, false).unwrap();
    // (The second file's size, in the list of files, says 10 bytes)
    let lists: Vec<usize> = (0..zip.len() - 4).filter(|&at| zip[at..at + 4] == [0x50, 0x4b, 0x01, 0x02]).collect();
    zip[lists[1] + 24..lists[1] + 28].copy_from_slice(&10u32.to_le_bytes());
    std::fs::write(dir.join("bomb.zip"), zip).unwrap();
    let (_, err, code) = run(&dir, "unzip bomb.zip out");
    assert!(err.contains("bomb.bin is damaged (its check doesn't match)") && code == 1, "{err}");
    assert_eq!(std::fs::read_to_string(dir.join("out/ok.txt")).unwrap(), "fine");
    let left: Vec<String> = std::fs::read_dir(dir.join("out")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, ["ok.txt"]);
}

/// A line end in a mail's subject, sender or recipients (from a script's data) started a header of its own in the
/// message sent, as .NET's MailMessage refuses.
#[test]
fn mail_refuses_line_ends_in_its_headers() {
    for script in [
        "mail --from a@b.c --to d@e.f --subject \"Hi\\r\\nBcc: x@y.z\" --server s",
        "mail --from \"a@b.c\\nX: y\" --to d@e.f --server s",
        "mail --from a@b.c --to ([\"d@e.f\\r\\n\"]) --server s",
    ] {
        let (_, err, code, played) = run_on(&temp_dir("mail-lines"), mailing(), script);
        assert!(err.contains("can't hold a line end") && code == 1, "{script}: {err}");
        assert!(played.calls().is_empty(), "{script}");
    }
}

/// ping-host ran every ping it was asked for, waiting between them, with Ctrl+C unheeded until all were done.
#[test]
fn ping_host_stops_when_interrupted() {
    let (mut shell, _, err) = crate::testing::shell_in(&temp_dir("ping-stop"), Played::default());
    let interrupted = shell.interrupted.clone();
    // (Ctrl+C as the first ping answers)
    let played = std::sync::Arc::new(Played { os: "linux", ..Played::default() }.with("ping", move |_, _, out, _| {
        interrupted.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = write!(out, "PING h (127.0.0.1)\n40 bytes from 127.0.0.1: time=1 ms\n");
        0
    }));
    shell.system = played.clone();
    let code = shell.run_source("ping-host --count 50 --delay 0 h | ignore");
    assert_eq!(played.calls().len(), 1);
    assert!(code != 0 && err.text().contains("Interrupted"), "{}", err.text());
}

/// A delay between pings too long to count overflowed the time it was added to, a panic ending the shell.
#[test]
fn ping_host_takes_a_delay_of_any_length() {
    let (mut shell, _, err) = crate::testing::shell_in(&temp_dir("ping-delay"), Played::default());
    let interrupted = shell.interrupted.clone();
    // (Ctrl+C once it has waited after the first ping)
    let played = Played {
        os: "linux",
        on_sleep: Some(Box::new(move |_| interrupted.store(true, std::sync::atomic::Ordering::SeqCst))),
        ..Played::default()
    }
    .with("ping", |_, _, out, _| {
        let _ = write!(out, "PING h (127.0.0.1)\n40 bytes from 127.0.0.1: time=1 ms\n");
        0
    });
    let played = std::sync::Arc::new(played);
    shell.system = played.clone();
    let code = shell.run_source("ping-host --count 2 --delay 9223372036854775807 h | ignore");
    assert_eq!(played.calls().len(), 1);
    assert!(code != 0 && err.text().contains("Interrupted"), "{}", err.text());
}
