//! The tests of the windows commands.

use super::*;
use crate::builtins::testkit::run_on;
use crate::system::played::Played;
use crate::testing::temp_dir;

#[test]
fn registry_paths_and_values_read_as_reg_writes_them() {
    assert_eq!(reg_path("HKCU:\\Software\\Microsoft"), "HKCU\\Software\\Microsoft");
    assert_eq!(reg_path("Registry::HKEY_LOCAL_MACHINE\\SOFTWARE"), "HKEY_LOCAL_MACHINE\\SOFTWARE");
    let text = "\r\nHKEY_CURRENT_USER\\Software\\X\r\n    Path    REG_EXPAND_SZ    C:\\Tools;D:\\Bin\r\n    Count    REG_DWORD    0x1f\r\n";
    let values = reg_values(text);
    assert_eq!(values[0], ("Path".into(), "REG_EXPAND_SZ".into(), "C:\\Tools;D:\\Bin".into()));
    assert_eq!(reg_value(&values[1].1, &values[1].2), Value::Int(31));
}

#[test]
fn event_xml_is_read_for_its_parts() {
    let event = "<Event><System><Provider Name='Service Control Manager'/><EventID Qualifiers='16384'>7036</EventID><TimeCreated SystemTime='2026-03-05T14:07:09.250Z'/></System><RenderingInfo><Message>The service &amp; more.</Message><Level>Information</Level></RenderingInfo></Event>";
    assert_eq!(xml_attribute(event, "Provider", "Name").unwrap(), "Service Control Manager");
    assert_eq!(xml_text(event, "EventID").unwrap(), "7036");
    assert_eq!(xml_text(event, "Message").unwrap(), "The service & more.");
    assert_eq!(xml_attribute(event, "TimeCreated", "SystemTime").unwrap(), "2026-03-05T14:07:09.250Z");
}

#[test]
fn windows_stores_say_they_need_windows_elsewhere() {
    // (The played computer is Linux on every computer, Windows too)
    let (_, err, _) = crate::testing::run(&crate::testing::temp_dir("windows"), "registry get HKCU:\\Software x");
    assert!(err.contains("registry: works only on Windows"), "{err}");
}

/// A played Windows with reg, wevtutil and Windows PowerShell, which say what they were asked.
fn windows() -> Played {
    Played { os: "windows", ..Played::default() }
        .with("reg", |spawn, _, out, err| {
            let key = spawn.args.get(1).cloned().unwrap_or_default();
            match spawn.args[0].as_str() {
                "query" if key.ends_with("Missing") => {
                    let _ = write!(err, "ERROR: The system was unable to find the specified registry key or value.\r\n");
                    1
                }
                "query" if key.ends_with("Nameless") => 0,
                "query" if spawn.args.len() > 2 => {
                    let _ = write!(out, "\r\n{key}\r\n    {}    REG_DWORD    0x2a\r\n\r\n", spawn.args[3]);
                    0
                }
                "query" => {
                    let _ = write!(out, "\r\n{key}\r\n    (Default)    REG_SZ    the default\r\n    Path    REG_EXPAND_SZ    C:\\Tools\r\n    Big    REG_QWORD    0xffffffffffffffff\r\n    not a value line\r\n    List    REG_MULTI_SZ    a\\0b\\0\r\n    Empty    REG_SZ\r\n    Odd    REG_DWORD    zz\r\nHKEY_CURRENT_USER\\Sub\r\n");
                    0
                }
                "add" | "delete" if key.ends_with("Locked") => {
                    let _ = write!(err, "ERROR: Access is denied.");
                    1
                }
                _ => 0,
            }
        })
        .with("wevtutil", |spawn, _, out, err| {
            let log = spawn.args[1].as_str();
            if log == "Missing" {
                let _ = write!(err, "Failed to read events. The specified channel could not be found.");
                return 15007;
            }
            let event = |id: u32, when: &str, level: &str| {
                format!(
                    "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='{log} Source' Guid='{{1}}' EventSourceName='Other'/><EventID Qualifiers='16384'>{id}</EventID><Level>4</Level><TimeCreated SystemTime='{when}'/></System><RenderingInfo Culture='en-US'><Message>Event {id} &lt;in&gt; {log}</Message><Level>{level}</Level></RenderingInfo></Event>"
                )
            };
            let _ = write!(out, "{}\r\n{}\r\n", event(1, "2026-03-05T10:00:00.0000000Z", "Information"), event(2, "2026-03-05T12:00:00.5000000Z", "Warning"));
            0
        })
        .with("powershell", |spawn, _, _, err| {
            if spawn.args.last().is_some_and(|s| s.contains("fail.lnk")) {
                let _ = write!(err, "Exception calling \"Save\"");
                return 1;
            }
            0
        })
}

#[test]
fn registry_values_are_read_as_dotnet_reads_them() {
    let (out, err, code, played) = run_on(
        &temp_dir("registry-get"),
        windows(),
        "let all = (registry get HKCU:\\Software\\X); echo $all[''] $all.Path $all.Big ($all.List | join +) ($all.Empty == '') $all.Odd; registry get 'Registry::HKEY_CURRENT_USER/Software/X' Count; (registry get --all HKCU:\\Software\\X Count).Count",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("the default C:\\Tools -1 a+b true zz\n42\n42\n", "", 0));
    // (A name reg has no value for gives nothing)
    assert_eq!(run_on(&temp_dir("registry-none"), windows(), "registry get HKCU:\\Nameless Value | count").0, "0\n");
    let calls: Vec<Vec<String>> = played.calls().into_iter().map(|c| c.args).collect();
    assert_eq!(calls[0], ["query", "HKCU\\Software\\X"]);
    assert_eq!(calls[1], ["query", "HKEY_CURRENT_USER\\Software\\X", "/v", "Count"]);
}

#[test]
fn registry_values_are_set_with_their_types_and_removed() {
    let (out, err, code, played) = run_on(
        &temp_dir("registry-set"),
        windows(),
        "registry set HKCU:\\Software\\X Name text; registry set HKCU:\\Software\\X N (1 + 1); registry set -t qword HKCU:\\Software\\X Q 5; registry set --type ExpandString HKCU:\\Software\\X E '%HOME%'; registry set -t multistring HKCU:\\Software\\X M ([\"a\", \"b\"]); registry set -t binary HKCU:\\Software\\X B 00ff; registry set -t dword HKCU:\\Software\\X D 7; registry remove HKCU:\\Software\\X Name",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    let calls: Vec<String> = played.calls().into_iter().map(|c| c.args.join(" ")).collect();
    assert_eq!(
        calls,
        [
            "add HKCU\\Software\\X /v Name /t REG_SZ /d text /f",
            "add HKCU\\Software\\X /v N /t REG_DWORD /d 2 /f",
            "add HKCU\\Software\\X /v Q /t REG_QWORD /d 5 /f",
            "add HKCU\\Software\\X /v E /t REG_EXPAND_SZ /d %HOME% /f",
            "add HKCU\\Software\\X /v M /t REG_MULTI_SZ /d a\\0b /f",
            "add HKCU\\Software\\X /v B /t REG_BINARY /d 00ff /f",
            "add HKCU\\Software\\X /v D /t REG_DWORD /d 7 /f",
            "delete HKCU\\Software\\X /v Name /f",
        ]
    );
}

#[test]
fn registry_says_what_it_needs_and_what_reg_refused() {
    let dir = temp_dir("registry-fails");
    for (script, message) in [
        ("registry", "registry: needs get, set or remove, and a path"),
        ("registry get", "registry: needs get, set or remove, and a path"),
        ("registry set HKCU:\\X Name", "registry: set needs a name and a value"),
        ("registry remove HKCU:\\X", "registry: remove needs a name"),
        ("registry rename HKCU:\\X a", "registry: no 'rename': get, set or remove"),
        ("registry get HKCU:\\Missing", "registry: ERROR: The system was unable to find the specified registry key or value."),
        ("registry set HKCU:\\Locked N v", "registry: ERROR: Access is denied."),
        ("registry remove HKCU:\\Locked N", "registry: ERROR: Access is denied."),
    ] {
        let (_, err, code, _) = run_on(&dir, windows(), script);
        assert!(err.contains(message) && code == 1, "{script}: {err}");
    }
    let (_, err, _, _) = run_on(&dir, Played { os: "windows", ..Played::default() }, "registry get HKCU:\\X");
    assert!(err.contains("registry: needs Windows' reg"), "{err}");
    for script in ["registry get HKCU:\\X", "registry set HKCU:\\X N v", "registry remove HKCU:\\X N"] {
        let (_, err, _, _) = run_on(&dir, Played { os: "windows", ..Played::default() }.broken("reg"), script);
        assert!(err.contains("registry: it can't be started"), "{script}: {err}");
    }
}

#[test]
fn registry_reads_a_qword_of_all_ones_as_minus_one() {
    // (It was read as a signed number, which all ones overflow, so it came back as text)
    assert_eq!(reg_value("REG_QWORD", "0xffffffffffffffff"), Value::Int(-1));
    assert_eq!(reg_value("REG_DWORD", "0xffffffff"), Value::Int(4_294_967_295));
    assert_eq!(reg_value("REG_DWORD", "0x100000000"), Value::Str("0x100000000".into()));
}

/// A filter's text went into the event query as it was, so a provider named with a quote ended the query's text and
/// the rest became more of the query, and an Id or Level could be any query at all.
#[test]
fn an_event_filters_values_stay_values_in_the_query() {
    let (_, err, code, played) = run_on(&temp_dir("win-events-quotes"), windows(), "win-events --filter {LogName: \"System\", ProviderName: \"x' or '1'='1\"} | count; win-events --filter {LogName: \"System\", ProviderName: \"a'b\\\"c\"} | count");
    assert_eq!((err.as_str(), code), ("", 0));
    let calls: Vec<Vec<String>> = played.calls().into_iter().map(|c| c.args).collect();
    assert_eq!(calls[0][2], "/q:*[System[Provider[@Name=\"x' or '1'='1\"]]]");
    assert_eq!(calls[1][2], "/q:*[System[Provider[@Name=concat('a', \"'\", 'b\"c')]]]");
    let (_, err, code, played) = run_on(&temp_dir("win-events-ids"), windows(), "win-events --filter {LogName: \"System\", Id: \"1 or 1=1\"}");
    assert!(err.contains("win-events: the filter's Id needs numbers, not '1 or 1=1'") && code == 1, "{err}");
    assert!(played.calls().is_empty());
}

#[test]
fn event_logs_are_queried_filtered_and_read_newest_first() {
    let (out, err, code, played) = run_on(
        &temp_dir("win-events"),
        windows(),
        "let all = (win-events --log ([\"System\", \"Application\"])); $all.count; $all[0] | each { \"$($it.Id) $($it.LevelDisplayName) $($it.ProviderName) $($it.LogName) $($it.Message) $($it.TimeCreated | date -u --format HH:mm)\" }; win-events --max 1 --filter {LogName: \"System\", Id: [1, 2], Level: 4, ProviderName: \"System Source\", StartTime: (date --parse 2026-03-05T09:00:00Z), EndTime: \"2026-03-06\"} | count",
    );
    assert_eq!(err, "");
    assert_eq!((out.as_str(), code), ("4\n2 Warning System Source System Event 2 <in> System 12:00\n1\n", 0));
    let calls: Vec<Vec<String>> = played.calls().into_iter().map(|c| c.args).collect();
    assert_eq!(calls[0], ["qe", "System", "/q:*", "/f:RenderedXml", "/rd:true"]);
    assert_eq!(
        calls[2],
        [
            "qe",
            "System",
            "/q:*[System[TimeCreated[@SystemTime>='2026-03-05T09:00:00.000Z'] and TimeCreated[@SystemTime<='2026-03-06'] and (EventID=1 or EventID=2) and (Level=4) and Provider[@Name='System Source']]]",
            "/f:RenderedXml",
            "/rd:true",
            "/c:1",
        ]
    );
}

#[test]
fn an_events_level_is_named_from_its_rendering_not_its_number() {
    // (System's Level, a number, came first, so the name was always left empty)
    let (out, _, _, _) = run_on(&temp_dir("win-events-level"), windows(), "(win-events --log System)[1].LevelDisplayName");
    assert_eq!(out, "Information\n");
    let provider = "<Event><System><Provider EventSourceName='Other' Name='Real'/></System></Event>";
    assert_eq!(xml_attribute(provider, "Provider", "Name").unwrap(), "Real");
}

#[test]
fn event_logs_say_what_they_need_and_what_wevtutil_refused() {
    let dir = temp_dir("win-events-fails");
    let (_, err, _, _) = run_on(&dir, windows(), "win-events");
    assert!(err.contains("win-events: needs a log (System, Application ...)"), "{err}");
    let (_, err, _, _) = run_on(&dir, windows(), "win-events --log Missing");
    assert!(err.contains("win-events: Failed to read events."), "{err}");
    let (_, err, _, _) = run_on(&dir, windows(), "win-events --log System --max x");
    assert!(err.contains("win-events: --max needs a number, not 'x'"), "{err}");
}

#[test]
fn event_xml_without_its_parts_reads_as_empty() {
    assert_eq!(xml_text("<Level/>", "Level").unwrap(), "");
    assert_eq!(xml_text("<a>x</a>", "Level"), None);
    assert_eq!(xml_text("<Level>unclosed", "Level"), None);
    assert_eq!(xml_attribute("<Provider/>", "Provider", "Name"), None);
    assert_eq!(xml_attribute("<Provider Name=\"double\"/>", "Provider", "Name").unwrap(), "double");
    assert_eq!(xml_attribute("<Provider Name='open", "Provider", "Name"), None);
    assert_eq!(xml_attribute("<Provider Name='open>", "Provider", "Name"), None);
    assert_eq!(xml_attribute("<Provider Name=>", "Provider", "Name"), None);
    assert_eq!(xml_text("<Level", "Level"), None);
}

#[test]
fn shortcuts_are_saved_through_windows_powershell() {
    let (out, err, code, played) = run_on(
        &temp_dir("shortcut"),
        windows(),
        "shortcut {ShortcutPath: \"C:\\\\Users\\\\me\\\\Desktop\\\\App's.lnk\", TargetPath: \"C:\\\\App\\\\app.exe\", Arguments: \"--x\", WorkingDirectory: \"C:\\\\App\", IconLocation: \"C:\\\\App\\\\app.ico,0\", Description: \"The app\"}",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    let call = &played.calls()[0];
    assert_eq!(call.args[..3], ["-NoProfile", "-NonInteractive", "-Command"]);
    assert_eq!(
        call.args[3],
        "$l = (New-Object -ComObject WScript.Shell).CreateShortcut('C:\\Users\\me\\Desktop\\App''s.lnk'); $l.TargetPath = 'C:\\App\\app.exe'; $l.Arguments = '--x'; $l.WorkingDirectory = 'C:\\App'; if ('C:\\App\\app.ico,0') { $l.IconLocation = 'C:\\App\\app.ico,0' }; $l.Description = 'The app'; $l.Save()"
    );
    let dir = temp_dir("shortcut-fails");
    for (script, message) in [
        ("shortcut", "shortcut: needs the shortcut's map"),
        ("shortcut {TargetPath: \"x\"}", "shortcut: needs a ShortcutPath"),
        ("shortcut {ShortcutPath: \"fail.lnk\"}", "shortcut: Exception calling \"Save\""),
    ] {
        let (_, err, code, _) = run_on(&dir, windows(), script);
        assert!(err.contains(message) && code == 1, "{script}: {err}");
    }
}

#[test]
fn every_windows_store_says_it_needs_windows_elsewhere() {
    for (script, name) in [("registry get HKCU:\\X", "registry"), ("win-events --log System", "win-events"), ("shortcut {ShortcutPath: \"x.lnk\"}", "shortcut")] {
        let (_, err, code, played) = run_on(&temp_dir("not-windows"), Played { os: "linux", ..windows() }, script);
        assert!(err.contains(&format!("{name}: works only on Windows")) && code == 1, "{err}");
        assert!(played.calls().is_empty());
    }
}

/// A shortcut's value with a typographic quote (‘ ’ ‚ ‛), which PowerShell reads as ', ended its quotes and ran what
/// came after as PowerShell.
#[test]
fn a_shortcuts_values_cant_end_their_quotes() {
    let (_, err, _, played) = run_on(&temp_dir("shortcut-quotes"), windows(), "shortcut {ShortcutPath: \"a.lnk\", TargetPath: \"x\u{2019}; Remove-Item -Recurse C:\\\\; \u{2018}\"}");
    assert_eq!(err, "");
    assert!(played.calls()[0].args[3].contains("$l.TargetPath = 'x\u{2019}\u{2019}; Remove-Item -Recurse C:\\; \u{2018}\u{2018}';"), "{}", played.calls()[0].args[3]);
}

/// An event's attribute whose value wasn't in quotes and started with a character of more than one byte was cut
/// inside that character, which stopped the program.
#[test]
fn an_unquoted_attribute_starting_with_a_wide_character_doesnt_stop_it() {
    assert_eq!(xml_attribute("<Provider Name=\u{e9}t\u{e9} />", "Provider", "Name"), None);
    assert_eq!(xml_attribute("<Provider Name='\u{e9}t\u{e9}' />", "Provider", "Name").as_deref(), Some("\u{e9}t\u{e9}"));
}
