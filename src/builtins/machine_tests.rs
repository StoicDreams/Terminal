//! The tests of the machine commands.

use crate::computer::{Listener, NetAddress, ProcessInfo};
use crate::system::played::Played;
use crate::builtins::testkit::{fails, ok};
use crate::testing::{programs, shell_in, temp_dir};

fn process(id: u32, parent: u32, name: &str, command_line: &str) -> ProcessInfo {
    ProcessInfo { id, parent, name: name.into(), path: format!("/usr/bin/{name}"), command_line: command_line.into() }
}

fn computer() -> Played {
    let mut played = programs()
        .with("curl", |spawn, input, out, _| {
            let mut body = String::new();
            let _ = input.read_to_string(&mut body);
            let url = crate::testing::curl_words(&spawn.args).last().cloned().unwrap_or_default();
            let status = if url.ends_with("/missing") { 404 } else { 200 };
            let _ = write!(out, "HTTP/1.1 301 Moved\r\nLocation: x\r\n\r\nHTTP/1.1 {status} OK\r\nContent-Type: application/json\r\n\r\n");
            let _ = write!(out, "{{\"url\": \"{url}\", \"args\": {}, \"body\": \"{}\"}}", spawn.args.len(), body.replace('"', "'"));
            0
        })
        .with("wl-copy", |_, input, _, err| {
            let mut text = String::new();
            let _ = input.read_to_string(&mut text);
            if text == "copied text 1" { 0 } else { let _ = write!(err, "got {text:?}"); 1 }
        })
        .with_processes(vec![
            process(1, 0, "systemd", "/sbin/init"),
            process(10, 1, "pwsh", "pwsh ./PowerShell/RunLocal.ps1"),
            process(11, 10, "trunk", "trunk serve"),
            process(12, 11, "node", "node server.js"),
        ]);
    played.listeners = vec![Listener { address: "0.0.0.0".into(), port: 8109, pid: 11 }];
    played.addresses = vec![
        NetAddress { address: "127.0.0.1".into(), v6: false, interface: "lo".into(), loopback: true, up: true },
        NetAddress { address: "192.168.1.5".into(), v6: false, interface: "eth0".into(), loopback: false, up: true },
    ];
    played
}

fn run_on(played: Played, script: &str) -> (String, String, std::sync::Arc<Played>) {
    let dir = temp_dir("machine");
    let played = std::sync::Arc::new(played);
    let (mut shell, out, err) = shell_in(&dir, Played::default());
    shell.system = played.clone();
    shell.set_env("WAYLAND_DISPLAY", "wayland-0".into());
    shell.run_source(script);
    (out.text(), err.text(), played)
}

#[test]
fn processes_have_their_parents_and_are_stopped_by_id() {
    let (out, err, played) = run_on(computer(), "let p = (ps --id 12)\necho $p.ProcessName $p.Parent.ProcessName $p.Parent.Parent.CommandLine\n(ps --name 'tr*').Id\nkill 12 11\n(ps).count\nkill 99");
    assert_eq!(out, "node trunk pwsh ./PowerShell/RunLocal.ps1\n11\n2\n");
    assert!(err.contains("kill: 99: no process 99"), "{err}");
    assert_eq!(*played.stopped.lock().unwrap(), [12, 11]);
}

#[test]
fn ports_addresses_and_this_process() {
    let (out, err, _) = run_on(computer(), "(ports --port 8109).OwningProcess\n(ports --port 1).count\nip-addresses | where { !$it.Loopback } | get address\necho $pid");
    assert_eq!((out.as_str(), err.as_str()), ("11\n0\n192.168.1.5\n4000\n", ""));
}

#[test]
fn programs_are_started_without_waiting() {
    let (out, err, played) = run_on(computer(), "let p = (start --passthru --window git status)\necho $p.Id $p.ProcessName\nwait-pid --timeout 1 999");
    assert_eq!((out.as_str(), err.as_str()), ("5001 git\n", ""));
    let started = played.started.lock().unwrap();
    assert_eq!((started[0].0.args.clone(), started[0].1), (vec!["status".to_string()], true));
}

#[test]
fn web_requests_go_through_curl() {
    let (out, err, played) = run_on(
        computer(),
        "let r = (fetch --json https://example.com/api)\necho $r.url\n(fetch --full -X post -d '{\"a\": 1}' https://example.com/x).StatusCode\nfetch https://example.com/missing",
    );
    assert_eq!(out, "https://example.com/api\n200\n");
    assert!(err.contains("fetch: https://example.com/missing: the server answered 404"), "{err}");
    let calls = played.calls();
    assert_eq!(calls[1].args[..5], ["-sSL", "-D", "-", "-X", "POST"]);
}

#[test]
fn text_goes_on_the_clipboard_through_its_program() {
    let (_, err, played) = run_on(computer(), "echo 'copied text 1' | clip");
    assert_eq!(err, "");
    assert_eq!(played.calls()[0].program, "wl-copy");
}

#[test]
fn temporary_files_are_made_empty_and_their_own() {
    let dir = temp_dir("tempfile");
    let (mut shell, out, err) = shell_in(&dir, programs());
    shell.set_env("TMPDIR", crate::value::path_text(&dir));
    shell.run_source("let a = (tempfile)\nlet b = (tempfile)\necho ($a != $b) (exists --file $a) (len (cat $a))");
    assert_eq!((out.text().as_str(), err.text().as_str()), ("true true 0\n", ""));
}

/// A script's output, errors and exit code on a played computer, and the computer after.
fn on(played: Played, script: &str) -> (String, String, i32, std::sync::Arc<Played>) {
    crate::builtins::testkit::run_on(&temp_dir("machine"), played, script)
}

fn says(out: &mut dyn std::io::Write, text: &str) {
    let _ = write!(out, "{text}");
}

#[test]
fn ps_finds_processes_by_ids_and_names_and_fails_for_ones_not_there() {
    let (out, err, code, _) = on(computer(), "(ps --id ([10, 12])).count; (ps -n ([\"node\", \"PW*\"])).count; (ps --name 'zz*').count; let p = (ps --id 10); echo $p.Name $p.Path $p.ParentId $p.ProcessId $p.ParentProcessId ($p.Parent.Parent == null)");
    assert_eq!((out.as_str(), err.as_str(), code), ("2\n2\n0\npwsh /usr/bin/pwsh 1 10 1 true\n", "", 0));
    assert!(on(computer(), "ps --id 99").1.contains("ps: no process found"));
    assert!(on(computer(), "ps --name nothing").1.contains("ps: no process found"));
    assert!(on(computer(), "ps --id x").1.contains("ps: 'x' isn't a process id"));
}

#[test]
fn ps_stops_at_a_parent_that_loops_back() {
    let played = Played::default().with_processes(vec![process(5, 6, "a", ""), process(6, 5, "b", ""), process(7, 7, "own", "")]);
    let (out, err, _, _) = on(played, "let p = (ps --id 5); $p.Parent.Parent.Name; (ps --id 7).Parent == null");
    assert_eq!((out.as_str(), err.as_str()), ("a\ntrue\n", ""));
}

#[test]
fn kill_stops_processes_from_ps_and_needs_some() {
    let (out, err, code, played) = on(computer(), "ps --name node | kill; kill ([11]); [] | kill; (ps).count");
    assert_eq!((out.as_str(), err.as_str(), code), ("2\n", "", 0));
    assert_eq!(*played.stopped.lock().unwrap(), [12, 11]);
    let (_, err, _, _) = on(computer(), "kill 98 99");
    assert!(err.contains("kill: 98: no process 98; 99: no process 99"), "{err}");
    assert!(on(computer(), "kill x").1.contains("kill: 'x' isn't a process id"));
}

/// 2026-12-15: only -f was a flag, so `kill -TERM 12` failed and 12 went on running.
#[test]
fn kill_sends_signals_to_processes_and_groups() {
    let (out, err, code, played) = on(computer(), "kill -TERM 12; kill -9 11; kill -s int 12; kill --signal SIGUSR1 12; ps --name node | kill -15; kill -KILL -- -40; kill -2 -41 12; kill -- -42; kill -0 11");
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    let sent = played.signals.lock().unwrap().clone();
    let usr1 = if played.os == "macos" { 30 } else { 10 };
    assert_eq!(sent, [(12, false, 15), (11, false, 9), (12, false, 2), (12, false, usr1), (12, false, 15), (40, true, 9), (12, false, 2), (41, true, 2), (42, true, 9), (11, false, 0)]);
    assert!(played.stopped.lock().unwrap().is_empty());
    for (script, why) in [
        ("kill -TERM 98", "kill: 98: no process 98"),
        ("kill -s NOPE 12", "kill: no signal 'NOPE'"),
        ("kill -NOPE 12", "kill: no flag"),
        ("kill -TERM", "kill: needs the processes to send the signal to"),
        // (-1 is every process there is)
        ("kill -TERM -- -1", "kill: '-1' isn't a process id"),
        ("kill --name nothing", "kill: no process named nothing"),
    ] {
        let (_, err, code, played) = on(computer(), script);
        assert!(err.contains(why) && code == 1, "{script}: {err}");
        assert!(played.signals.lock().unwrap().is_empty(), "{script}");
    }
    let (_, err, _, played) = on(computer(), "kill -Name node; kill -Id 11 -Force");
    assert_eq!((err.as_str(), played.stopped.lock().unwrap().as_slice()), ("", [12, 11].as_slice()));
}

#[test]
fn kill_with_nothing_to_stop_says_so() {
    // (It once succeeded doing nothing)
    let (_, err, code, _) = on(computer(), "kill");
    assert!(err.contains("kill: needs the processes to stop") && code == 1, "{err}");
    let (_, err, code, _) = on(computer(), "wait-pid");
    assert!(err.contains("wait-pid: needs the processes to wait for") && code == 1, "{err}");
}

#[test]
fn wait_pid_waits_for_started_and_listed_processes() {
    let (out, err, code, _) = on(computer(), "let p = (start --passthru git); wait-pid $p; [$p] | wait-pid; wait-pid 999; echo done");
    assert_eq!((out.as_str(), err.as_str(), code), ("done\n", "", 0));
    let (_, err, code, _) = on(computer(), "wait-pid --timeout 0 12");
    assert!(err.contains("wait-pid: the processes are still running") && code == 1, "{err}");
    assert!(on(computer(), "wait-pid x").1.contains("wait-pid: 'x' isn't a process id"));
    assert!(on(computer(), "wait-pid --timeout x 12").1.contains("wait-pid: --timeout needs a number, not 'x'"));
    // (Ctrl+C while it waits stops the script, as Wait-Process is stopped: no failure a `try` takes)
    let (mut shell, out, err) = pressing_ctrl_c("wait-pid", 1);
    let code = shell.run_source("set stop-on-error\ntry { wait-pid 12 } catch { print caught }\nprint after");
    assert!(err.text().contains("Interrupted") && out.text().is_empty() && code == 1, "{}", err.text());
}

/// A shell on the played computer whose waits press Ctrl+C from the `after`th on, its output and errors kept.
fn pressing_ctrl_c(name: &str, after: usize) -> (crate::shell::Shell, crate::system::Captured, crate::system::Captured) {
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (pressed, waits) = (flag.clone(), std::sync::atomic::AtomicUsize::new(0));
    let played = Played {
        on_sleep: Some(Box::new(move |_| {
            if waits.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 >= after {
                pressed.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        })),
        ..computer()
    };
    let (mut shell, out, err) = shell_in(&temp_dir(name), Played::default());
    shell.system = std::sync::Arc::new(played);
    shell.interrupted = flag;
    (shell, out, err)
}

#[test]
fn start_passes_arguments_folders_and_files() {
    let dir = temp_dir("start");
    std::fs::write(dir.join("in.txt"), "input").unwrap();
    let played = programs().with("tool", |spawn, _, out, err| {
        says(out, &format!("out {}", spawn.args.join("|")));
        says(err, "err");
        3
    });
    let (out, err, code, played) = crate::builtins::testkit::run_on(
        &dir,
        played,
        "start --args ([\"d\"]) --arg-line 'e \"f g\" \\\"h' --dir sub tool a ([\"b\", \"c\"]); start --out o.txt --err e.txt --in in.txt tool x; let w = (start --wait --passthru --out w.txt tool y); echo $w.ExitCode $w.HasExited $w.ProcessName; start --wait --in in.txt tool; start -w tool",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("3 true tool\n", "", 0));
    let started = played.started.lock().unwrap();
    assert_eq!(started[0].0.args, ["a", "b", "c", "d", "e", "f g", "\"h"]);
    assert_eq!(started[0].0.cwd, dir.join("sub"));
    assert!(!started[0].1);
    assert_eq!(std::fs::read_to_string(dir.join("o.txt")).unwrap(), "out x");
    assert_eq!(std::fs::read_to_string(dir.join("e.txt")).unwrap(), "err");
    assert_eq!(std::fs::read_to_string(dir.join("w.txt")).unwrap(), "out y");
    assert_eq!(played.calls().len(), 3);
}

#[test]
fn start_says_what_it_cant_open() {
    assert!(on(computer(), "start").1.contains("start: needs a program"));
    assert!(on(computer(), "start --in missing.txt git").1.contains("start: missing.txt: "));
    assert!(on(computer(), "start --out no/folder/o.txt git").1.contains("start: no/folder/o.txt: "));
    assert!(on(computer(), "start --err no/folder/e.txt git").1.contains("start: no/folder/e.txt: "));
    assert!(on(computer(), "start --info {Arguments: \"x\"}").1.contains("start: --info needs a FileName"));
    // (Not a program, and nothing here opens documents)
    assert!(on(computer(), "start https://example.com").1.contains("start: needs the program xdg-open, which isn't installed"));
}

#[test]
fn start_gives_the_words_after_the_program_to_the_program() {
    // (They were once read as start's own flags, so start git --version failed)
    let (out, err, code, played) = on(computer(), "start --wait git --version -x; start git --dir d");
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
    assert_eq!(played.calls()[0].args, ["--version", "-x"]);
    let started = played.started.lock().unwrap();
    assert_eq!(started[0].0.args, ["--dir", "d"]);
}

#[test]
fn start_opens_addresses_and_documents_with_the_computers_opener() {
    for (os, opener, words) in [("linux", "xdg-open", vec!["page.html"]), ("macos", "open", vec!["page.html"]), ("windows", "powershell", vec!["-NoProfile", "-NonInteractive", "-Command", "Start-Process -FilePath 'page.html'"])] {
        let played = Played { os, ..Played::default() }.with(opener, |_, _, _, _| 0);
        let (_, err, code, played) = on(played, "start page.html");
        assert_eq!((err.as_str(), code), ("", 0), "{os}");
        let started = played.started.lock().unwrap();
        assert_eq!((started[0].0.program.as_str(), started[0].0.args.clone()), (opener, words.iter().map(|w| w.to_string()).collect::<Vec<_>>()), "{os}");
    }
}

#[test]
fn start_as_an_administrator_goes_through_sudo_or_windows_powershell() {
    let (_, err, _, played) = on(programs().with("sudo", |_, _, _, _| 0), "start --verb RunAs git pull");
    assert_eq!(err, "");
    let started = played.started.lock().unwrap();
    assert_eq!((started[0].0.program.as_str(), started[0].0.args.clone()), ("sudo", vec!["git".to_string(), "pull".into()]));
    let windows = Played { os: "windows", ..Played::default() }.with("powershell", |_, _, _, _| 0);
    let (_, err, _, played) = on(windows, "start --verb runas --wait \"C:\\\\it's\\\\tool.exe\" a \"b'c\"; start --verb runas tool");
    assert_eq!(err, "");
    let calls = played.calls();
    assert_eq!(calls[0].args, ["-NoProfile", "-Command", "Start-Process -Verb RunAs -FilePath 'C:\\it''s\\tool.exe' -ArgumentList 'a b''c' -Wait"]);
    let started = played.started.lock().unwrap();
    assert_eq!(started[0].0.args[2], "Start-Process -Verb RunAs -FilePath 'tool'");
}

#[test]
fn start_takes_a_process_start_infos_map() {
    let played = programs().with("tool", |spawn, _, out, _| {
        says(out, &spawn.args.join("|"));
        0
    });
    let (out, err, code, played) = on(
        played,
        "let p = (start --info {FileName: \"tool\", ArgumentList: [\"a b\"], RedirectStandardOutput: true, WorkingDirectory: \"w\", UseShellExecute: true, CreateNoWindow: false}); proc-output $p; let q = (start {FileName: \"tool\", Arguments: \"x \\\"y z\\\"\", WorkingDirectory: \"\", RedirectStandardError: true}); proc-output $q",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("a b\nx|y z\n", "", 0));
    let started = played.started.lock().unwrap();
    assert!(started[0].1 && started[0].0.cwd.ends_with("w"));
    assert!(!started[1].1);
}

/// A ProcessStartInfo's Environment is the program's whole environment: what was added reaches it, and what was taken
/// out doesn't (2026-12-10: the tests' own PATH and log never reached the scripts they ran).
#[test]
fn a_process_start_infos_environment_is_the_programs_whole_environment() {
    let played = programs().with("tool", |spawn, _, out, _| {
        let mut env: Vec<String> = spawn.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        env.sort();
        says(out, &env.join("|"));
        0
    });
    let (out, err, code, _) = on(played, "let p = (start {FileName: \"tool\", RedirectStandardOutput: true, Environment: {A: \"1\", B: null, PATH: \"/x\"}}); proc-output $p");
    assert_eq!((out.as_str(), err.as_str(), code), ("A=1|PATH=/x\n", "", 0));
}

/// `which --info` gives each command as PowerShell's Get-Command does, a program's Source its file, and --program
/// looks past a function of the same name (2026-12-10: `(Get-Command pwsh).Source` was nothing, so Benchmarks.ps1's
/// tests gave no -Prox and it built the crate in their temporary folder).
#[test]
fn which_info_gives_commands_as_get_command_does() {
    let played = programs().with("tool", |_, _, _, _| 0);
    let script = "fn tool() { }; let p = (which --info --program tool); echo $p.Name $p.CommandType ($p.Source == $p.Path) ($p.Source == $p.Definition) ($p.Source | ends-with tool); \
        let f = (which --info tool); echo $f.Name $f.CommandType ($f.Path == null); which --info nothing; echo $?";
    let (out, err, code, _) = on(played, script);
    assert_eq!((out.as_str(), err.as_str(), code), ("tool Application true true true\ntool Function true\n1\n", "", 0));
}

#[test]
fn a_command_line_is_split_into_words_as_programs_read_it() {
    use super::command_line_words;
    assert_eq!(command_line_words("  a  \"b c\" d\\\"e \"\" f"), ["a", "b c", "d\"e", "", "f"]);
    assert_eq!(command_line_words("x\"y z\"w"), ["xy zw"]);
    assert!(command_line_words("   ").is_empty());
}

#[test]
fn started_programs_say_their_exit_code_output_and_whether_theyve_ended() {
    let played = programs().with("tool", |_, _, out, err| {
        says(out, "the output");
        says(err, "the errors");
        4
    });
    let (out, err, code, _) = on(
        played,
        "let p = (start --capture --passthru tool); proc-exit $p; proc-exited $p; proc-output $p; proc-output --errors $p; task-result {Task: \"output\", Process: $p}; task-result {Task: \"errors\", Process: $p}; let q = (start --passthru tool); proc-output $q | len",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("4\ntrue\nthe output\nthe errors\nthe output\nthe errors\n0\n", "", 0));
    let (out, err, _, _) = on(
        computer(),
        "proc-exit {ExitCode: 2}; (proc-exit 77) == null; proc-exited 12; proc-exited 77; proc-exited {HasExited: true}; proc-exited {Name: \"x\"}; task-result {Result: 5}; (task-result 1) == null",
    );
    assert_eq!((out.as_str(), err.as_str()), ("2\ntrue\nfalse\ntrue\ntrue\nfalse\n5\ntrue\n", ""));
    for (script, message) in [
        ("proc-exit", "proc-exit: needs a process"),
        ("proc-exited", "proc-exited: needs a process"),
        ("proc-output", "proc-output: needs a process"),
        ("proc-output 12", "proc-output: needs a process start --capture started"),
        ("task-result", "task-result: needs a task"),
        ("task-result {Task: \"output\", Process: 12}", "task-result: the process isn't one start --capture started"),
    ] {
        assert!(on(computer(), script).1.contains(message), "{script}");
    }
}

#[test]
fn proc_affinity_reads_and_keeps_a_processes_processors() {
    let (out, err, code, played) = on(computer(), "proc-affinity; proc-affinity (ps --id 12); proc-affinity --set 5 12; proc-affinity --set 1");
    assert_eq!((out.as_str(), err.as_str(), code), ("2\n2\n", "", 0));
    assert_eq!(*played.affinities.lock().unwrap(), [(12, 5), (4000, 1)]);
    assert!(on(computer(), "proc-affinity --set x").1.contains("proc-affinity: --set needs a number, not 'x'"));
}

#[test]
fn ports_and_network_interfaces_as_dotnet_names_them() {
    let mut played = computer();
    played.listeners.push(Listener { address: "::".into(), port: 443, pid: 10 });
    played.addresses.push(NetAddress { address: "fe80::1".into(), v6: true, interface: "eth0".into(), loopback: false, up: true });
    played.addresses.push(NetAddress { address: "10.9.0.2".into(), v6: false, interface: "tun0".into(), loopback: false, up: false });
    let (out, err, _, _) = on(
        played,
        "ports | each { \"$($it.LocalAddress) $($it.LocalPort) $($it.State) $($it.OwningProcess)\" }; ip-addresses | each { \"$($it.Address) $($it.AddressFamily) $($it.Interface) $($it.Up)\" }; net-interfaces | each { \"$($it.Name) $($it.OperationalStatus) $($it.NetworkInterfaceType) $($it.UnicastAddresses.count)\" }; (net-interfaces)[1].UnicastAddresses[1].Address.AddressFamily; \"$((net-interfaces)[0].UnicastAddresses[0].Address)\"",
    );
    assert_eq!(err, "");
    assert_eq!(
        out,
        "0.0.0.0 8109 Listen 11\n:: 443 Listen 10\n127.0.0.1 InterNetwork lo true\n192.168.1.5 InterNetwork eth0 true\nfe80::1 InterNetworkV6 eth0 true\n10.9.0.2 InterNetwork tun0 false\nlo Up Loopback 1\neth0 Up Ethernet 2\ntun0 Down Ethernet 1\nInterNetworkV6\n127.0.0.1\n"
    );
    assert!(on(computer(), "ports --port x").1.contains("ports: --port needs a number, not 'x'"));
}

#[test]
fn free_port_is_a_port_no_program_listens_on() {
    // (The computer's answer: the real one's is checked by the end-to-end tests)
    assert_eq!(ok("free-port"), "49152\n");
    let (_, err, code, _) = crate::builtins::testkit::run_on(&temp_dir("free-port"), Played { refusing: Some("not allowed"), ..Played::default() }, "free-port");
    assert!(err.contains("free-port: not allowed") && code == 1, "{err}");
}

#[test]
fn title_case_capitalizes_words_but_keeps_ones_in_capitals() {
    assert_eq!(ok("title-case 'hello wORLD of NASA'; [\"élan vital\", \"x-ray 2go\"] | title-case | join ,; title-case ''"), "Hello World Of NASA\nÉlan Vital,X-ray 2Go\n\n");
}

#[test]
fn the_clipboard_is_written_and_read_through_each_computers_program() {
    let keep = |name: &'static str| {
        move |_: &crate::system::Spawn, input: &mut dyn std::io::Read, _: &mut dyn std::io::Write, _: &mut dyn std::io::Write| {
            let mut text = String::new();
            let _ = input.read_to_string(&mut text);
            if text.contains("fail") { 1 } else { i32::from(name.is_empty()) }
        }
    };
    let paste = |text: &'static str| move |_: &crate::system::Spawn, _: &mut dyn std::io::Read, out: &mut dyn std::io::Write, _: &mut dyn std::io::Write| {
        says(out, text);
        0
    };
    // (Linux without Wayland: xclip, or xsel when there's no xclip)
    let (out, err, _, played) = on(Played::default().with("xclip", keep("xclip")), "clip a b; clip --get");
    assert_eq!((out.as_str(), err.as_str()), ("", ""));
    assert_eq!(played.calls().iter().map(|c| c.args.join(" ")).collect::<Vec<_>>(), ["-selection clipboard", "-o -selection clipboard"]);
    let (_, err, _, played) = on(Played::default().with("xsel", keep("xsel")), "clip x");
    assert_eq!((err.as_str(), played.calls()[0].args.join(" ")), ("", "--clipboard --input".to_string()));
    let (out, err, _, _) = on(Played::default().with("xsel", paste("one\ntwo\n")), "clip --get | count");
    assert_eq!((out.as_str(), err.as_str()), ("2\n", ""));
    // (Wayland's own, read and added to)
    let wayland = || Played::default().with("wl-copy", keep("wl-copy")).with("wl-paste", paste("before"));
    let (mut shell, _, err) = shell_in(&temp_dir("clip"), Played::default());
    let played = std::sync::Arc::new(wayland());
    shell.system = played.clone();
    shell.set_env("WAYLAND_DISPLAY", "wayland-0".into());
    shell.run_source("clip -g; clip --append after; [\"x\", \"y\"] | clip");
    assert_eq!(err.text(), "");
    let calls = played.calls();
    assert_eq!(calls.iter().map(|c| format!("{} {}", c.program, c.args.join(" "))).collect::<Vec<_>>(), ["wl-paste -n", "wl-paste -n", "wl-copy ", "wl-copy "]);
    // (macOS and Windows)
    let mac = Played { os: "macos", ..Played::default() }.with("pbcopy", keep("pbcopy")).with("pbpaste", paste("mac"));
    let (out, err, _, played) = on(mac, "clip m; clip --get");
    assert_eq!((out.as_str(), err.as_str()), ("mac\n", ""));
    assert_eq!(played.calls()[0].program, "pbcopy");
    let windows = || Played { os: "windows", ..Played::default() }.with("clip", keep("clip"));
    let (_, err, _, played) = on(windows(), "clip w");
    assert_eq!((err.as_str(), played.calls()[0].program.as_str()), ("", "clip"));
    assert!(on(windows(), "clip --get").1.contains("clip: this computer has no clipboard program"));
    assert!(on(Played::default(), "clip x").1.contains("clip: this computer has no clipboard program (wl-clipboard, xclip or xsel on Linux)"));
    assert!(on(Played::default().with("xclip", keep("xclip")), "clip fail").1.contains("clip: "));
    let failing = Played::default().with("xclip", |_, _, _, err| {
        says(err, "no display");
        1
    });
    assert!(on(failing, "clip --get").1.contains("clip: no display"));
}

#[test]
fn clip_append_puts_the_text_on_a_line_after_the_clipboards() {
    // (It once ran the two together, where Set-Clipboard -Append puts the new text on a line of its own)
    let played = |before: &'static str| {
        Played::default().with("xclip", move |spawn, input, out, _| {
            if spawn.args[0] == "-o" {
                says(out, before);
                return 0;
            }
            let mut text = String::new();
            let _ = input.read_to_string(&mut text);
            i32::from(text != "before\nafter" && text != "after")
        })
    };
    let (_, err, code, _) = on(played("before\n"), "clip -a after");
    assert_eq!((err.as_str(), code), ("", 0));
    let (_, err, code, _) = on(played("before"), "clip -a after");
    assert_eq!((err.as_str(), code), ("", 0));
    let (_, err, code, _) = on(played(""), "clip -a after");
    assert_eq!((err.as_str(), code), ("", 0));
}

/// What each played curl was given, as curl reads it (its config file read in).
type Seen = std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>;

/// A played curl: each address answers as its path says.
fn web() -> Played {
    web_seen().0
}

/// A played curl, and what it's given.
fn web_seen() -> (Played, Seen) {
    let seen = Seen::default();
    let kept = seen.clone();
    let played = programs().with("curl", move |spawn, input, out, err| {
        let mut body = String::new();
        let _ = input.read_to_string(&mut body);
        let words = crate::testing::curl_words(&spawn.args);
        kept.lock().unwrap().push(words.clone());
        let url = words.last().cloned().unwrap_or_default();
        let path = url.rsplit('/').next().unwrap_or_default();
        match path {
            "down" => {
                says(err, "Could not resolve host\n");
                6
            }
            "text" => {
                says(out, "HTTP/2 200\nContent-Type: text/plain\n\nplain words");
                0
            }
            "looks-json" => {
                says(out, "HTTP/2 200\n\n[1, 2]");
                0
            }
            "bad-json" => {
                says(out, "HTTP/2 200\r\nContent-Type: application/json\r\n\r\n{nope");
                0
            }
            "error" => {
                says(out, "HTTP/2 500\r\n\r\n   ");
                0
            }
            "bare" => {
                says(out, "no headers at all");
                0
            }
            "unended" => {
                says(out, "HTTP/2 200 OK\r\nX: y");
                0
            }
            _ => {
                says(out, &format!("HTTP/2 200\r\nContent-Type: application/json\r\n\r\n{{\"args\": \"{}\", \"body\": \"{}\"}}", words.join(" "), body.replace('"', "'")));
                0
            }
        }
    });
    (played, seen)
}

#[test]
fn fetch_sends_methods_headers_bodies_and_options_to_curl() {
    // (-H given more than once sends each header: all but the last were once lost)
    let (web, seen) = web_seen();
    let (out, err, code, _) = on(
        web,
        "(fetch --rest -X put -H 'A: 1' --headers ([\"B: 2\"]) --content-type application/json --user-agent agent --timeout 5 -d {k: \"v\"} https://x/api).body; (fetch --rest -H {C: 3} -d ([1]) https://x/api).body; fetch --rest https://x/text; (fetch --rest https://x/looks-json).count; (fetch --body 'raw' https://x/api).length > 0",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("{'k':'v'}\n[1]\nplain words\n2\ntrue\n", "", 0));
    let args = |i: usize| seen.lock().unwrap()[i].clone();
    assert_eq!(args(0), ["-sSL", "-D", "-", "-X", "PUT", "-A", "agent", "--max-time", "5", "--data-binary", "@-", "--header", "A: 1", "--header", "B: 2", "--header", "Content-Type: application/json", "--url", "https://x/api"]);
    assert_eq!(args(1)[5..7], ["--header", "C: 3"]);
}

#[test]
fn fetch_saves_to_files_gives_the_whole_response_and_says_what_failed() {
    let dir = temp_dir("fetch");
    let (out, err, code, played) = crate::builtins::testkit::run_on(&dir, web(), "fetch -o page.json https://x/api; let r = (fetch --full https://x/text); echo $r.StatusCode $r.Content $r.Headers[\"Content-Type\"]; fetch https://x/bare; echo (fetch --full https://x/unended).StatusCode");
    assert_eq!((out.as_str(), err.as_str(), code), ("200 plain words text/plain\nno headers at all\n0\n", "", 0));
    assert_eq!(played.calls()[0].args[3..5], ["-o".to_string(), crate::value::path_text(&dir.join("page.json"))]);
    for (script, message) in [
        ("fetch", "fetch: needs a web address"),
        ("fetch https://x/down", "fetch: https://x/down: Could not resolve host"),
        ("fetch --json https://x/text", "fetch: https://x/text didn't answer with JSON: "),
        ("fetch --rest https://x/bad-json", "fetch: https://x/bad-json didn't answer with JSON: "),
        ("fetch https://x/error", "fetch: https://x/error: the server answered 500\n"),
    ] {
        let (_, err, code, _) = on(web(), script);
        assert!(err.contains(message) && code == 1, "{script}: {err}");
    }
    assert!(on(Played::default(), "fetch https://x").1.contains("fetch: needs the program curl, which isn't installed"));
}

#[test]
fn fetch_takes_invoke_restmethods_parameters_as_a_map() {
    let (web_seen, seen) = web_seen();
    let (out, err, code, _) = on(
        web_seen,
        "let p = {Uri: \"https://x/api\", Method: \"Post\", Headers: {H: 1}, Body: \"b\", ContentType: \"text/plain\", UserAgent: \"ua\", TimeoutSec: 9, UseBasicParsing: true, ErrorAction: \"Stop\"}; (fetch --json --params $p).body; fetch --rest --full --params {Uri: \"https://x/text\"} | get StatusCode; fetch --params {Uri: \"https://x/api\", OutFile: \"o.json\"}",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("b\n200\n", "", 0));
    assert_eq!(seen.lock().unwrap()[0][..15], ["-sSL", "-D", "-", "-X", "POST", "-A", "ua", "--max-time", "9", "--data-binary", "@-", "--header", "H: 1", "--header", "Content-Type: text/plain"]);
    assert!(on(web(), "fetch --params {Uri: \"x\", Proxy: \"p\"}").1.contains("fetch: no parameter proxy it knows"));
    assert!(on(web(), "fetch --params {Method: \"Get\"}").1.contains("fetch: the parameters need a Uri"));
    assert!(on(web(), "fetch --params 5").1.contains("fetch: the parameters need a Uri"));
}

#[test]
fn read_line_writes_its_prompt_and_gives_what_was_typed() {
    // (The tests' shell reads nothing typed)
    let (out, err, code) = crate::testing::run(&temp_dir("read-line"), "let a = (read-line 'Name'); let b = (read-line --secret Password); \"[$a][$b]\"");
    assert_eq!((out.as_str(), err.as_str(), code), ("Name: Password: \n[][]\n", "", 0));
}

#[test]
fn tempfile_takes_an_extension_and_says_when_the_folder_isnt_there() {
    let dir = temp_dir("tempfile-ext");
    let (out, err, code, _) = crate::builtins::testkit::run_on(&dir, Played::default(), &format!("export TMPDIR='{}'; let f = (tempfile --ext .json); (basename $f) =~ '^tmp[0-9a-f]{{8}}\\.json$'; dirname $f", crate::value::path_text(&dir)));
    assert_eq!((out, err, code), (format!("true\n{}\n", crate::value::path_text(&dir)), String::new(), 0));
    assert!(fails("export TMPDIR=/no/such/folder/here; tempfile").contains("tempfile: /no/such/folder/here: "));
    // (With none set, the computer's own: here the test's folder, so the file is made on any computer, where /tmp
    // isn't there on Windows)
    let own = temp_dir("tempfile-own");
    let (out, err, _, _) = on(Played { temp: Some(crate::value::path_text(&own)), ..Played::default() }, "unset TMPDIR; tempfile");
    let made = std::path::PathBuf::from(out.trim());
    assert!(err.is_empty() && made.parent() == Some(own.as_path()) && made.is_file(), "{out}{err}");
}

#[test]
fn programs_that_cant_be_started_say_why() {
    let broken = || Played::default().broken("curl").broken("tool").broken("xclip").broken("wl-paste").with("wl-copy", |_, _, _, _| 0);
    for (script, message) in [
        ("fetch https://x", "fetch: curl: it can't be started"),
        ("start tool", "start: tool: it can't be started"),
        ("start --wait tool", "start: it can't be started"),
        ("clip x", "clip: xclip: it can't be started"),
        ("clip --get", "clip: xclip: it can't be started"),
    ] {
        let (_, err, code, _) = on(broken(), script);
        assert!(err.contains(message) && code == 1, "{script}: {err}");
    }
    let (mut shell, _, err) = shell_in(&temp_dir("clip-broken"), Played::default());
    shell.system = std::sync::Arc::new(broken());
    shell.set_env("WAYLAND_DISPLAY", "wayland-0".into());
    shell.run_source("clip --append x");
    assert!(err.text().contains("clip: wl-paste: it can't be started"), "{}", err.text());
}

#[test]
fn start_with_only_a_file_name_in_its_map_and_a_response_header_without_a_colon() {
    let (_, err, code, played) = on(computer(), "start --info {FileName: \"git\"}");
    assert_eq!((err.as_str(), code), ("", 0));
    assert!(played.started.lock().unwrap()[0].0.args.is_empty());
    let odd = programs().with("curl", |_, _, out, _| {
        says(out, "HTTP/1.1 200 OK\r\nno colon here\r\nX-Kept: yes\r\n\r\nbody");
        0
    });
    let (out, err, _, _) = on(odd, "let r = (fetch --full https://x); echo $r.Content ($r.Headers | to-json --compress)");
    assert_eq!((out.as_str(), err.as_str()), ("body {\"X-Kept\":\"yes\"}\n", ""));
    let (out, _, _) = crate::testing::run(&temp_dir("read-line"), "let line = (read-line); \"[$line]\"");
    assert_eq!(out, "[]\n");
}

#[test]
fn a_computer_that_wont_say_fails_each_command_asking_it() {
    let refusing = || Played { refusing: Some("not allowed"), ..computer() };
    for (script, name) in [
        ("ps", "ps"),
        ("wait-pid 12", "wait-pid"),
        ("proc-exited 12", "proc-exited"),
        ("proc-affinity", "proc-affinity"),
        ("proc-affinity --set 1", "proc-affinity"),
        ("ports", "ports"),
        ("ip-addresses", "ip-addresses"),
        ("net-interfaces", "net-interfaces"),
    ] {
        let (_, err, code, _) = on(refusing(), script);
        assert!(err.contains(&format!("{name}: not allowed")) && code == 1, "{script}: {err}");
    }
}

/// A catch knows the status a failed web request was answered with, as PowerShell's
/// `$_.Exception.Response.StatusCode`, so a script can tell a version not on crates.io (404) from a failure to ask
/// (2026-12-10: it was empty, and the Publish page's check stopped on the 404 it was looking for).
#[test]
fn a_catch_knows_a_failed_web_requests_status() {
    let script = "$ErrorActionPreference = 'Stop'\nforeach ($url in 'https://example.com/missing', 'https://example.com/api') {\n    try { Invoke-RestMethod $url | Out-Null; 'found' }\n    catch { \"status $($_.Exception.Response.StatusCode) $([int]$_.Exception.Response.StatusCode.value__ -eq 404)\" }\n}\ntry { throw 'own' } catch { \"own [$($_.Exception.Response.StatusCode)]\" }";
    let translated = crate::translate::powershell(script).unwrap().text;
    let (out, err, _) = run_on(computer(), &translated);
    assert_eq!((out.as_str(), err.as_str()), ("status 404 true\nfound\nown []\n", ""));
}

/// A web address or document opened on Windows went through `cmd /c start`, which reads & | < > in it as commands of
/// its own: an address from a page or variable could run any command. It goes through Start-Process, quoted.
#[test]
fn an_address_opened_on_windows_is_never_read_as_commands() {
    let windows = || Played { os: "windows", ..Played::default() }.with("powershell", |_, _, _, _| 0);
    let (_, err, code, played) = on(windows(), "start 'https://x.test/?a=1&calc|whoami' \"two words\"");
    assert_eq!((err.as_str(), code), ("", 0));
    let started = played.started.lock().unwrap();
    assert_eq!(started[0].0.program, "powershell");
    assert_eq!(started[0].0.args[3], "Start-Process -FilePath 'https://x.test/?a=1&calc|whoami' -ArgumentList '\"two words\"'");
}

/// PowerShell ends single-quoted text at ‘ ’ ‚ ‛ as well as ', so a value with one of them in a shortcut or a program
/// started as an administrator ended its quotes and ran the rest as PowerShell; each is doubled now.
#[test]
fn typographic_quotes_cant_end_powershells_quotes() {
    use crate::translate::ps_quoted;
    assert_eq!(ps_quoted("a'b\u{2018}c\u{2019}d\u{201a}e\u{201b}f"), "'a''b\u{2018}\u{2018}c\u{2019}\u{2019}d\u{201a}\u{201a}e\u{201b}\u{201b}f'");
    let windows = Played { os: "windows", ..Played::default() }.with("powershell", |_, _, _, _| 0);
    let (_, err, _, played) = on(windows, "start --verb runas --wait \"tool\u{2019}; calc; \u{2019}\" \"x\u{2018}y\"");
    assert_eq!(err, "");
    assert_eq!(played.calls()[0].args[2], "Start-Process -Verb RunAs -FilePath 'tool\u{2019}\u{2019}; calc; \u{2019}\u{2019}' -ArgumentList 'x\u{2018}\u{2018}y' -Wait");
}

/// Arguments given to a program started as an administrator were each in quotes but joined by Start-Process with
/// spaces alone, so one with a space became two; they're quoted as Windows' programs read them.
#[test]
fn windows_arguments_are_quoted_as_programs_read_them() {
    use super::windows_arg;
    assert_eq!(windows_arg("plain"), "plain");
    assert_eq!(windows_arg(""), "\"\"");
    assert_eq!(windows_arg("two words"), "\"two words\"");
    assert_eq!(windows_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
    assert_eq!(windows_arg("C:\\dir\\ x\\"), "\"C:\\dir\\ x\\\\\"");
    // (Read back by the splitting programs use)
    for word in ["two words", "say \"hi\"", "C:\\dir\\ x\\", "a\\\"b"] {
        assert_eq!(super::command_line_words(&windows_arg(word)).len(), 1, "{word}");
    }
}

/// An address starting with - was given to curl as a word of its own, which curl read as an option (`--config`
/// reads a file of options, `-o` writes one); and a header starting with @ made curl send a file's lines as headers.
#[test]
fn fetch_never_gives_curl_an_address_or_header_as_an_option() {
    let (web_seen, seen) = web_seen();
    let (_, err, _, _) = on(web_seen, "fetch '-o/tmp/x'");
    let args = seen.lock().unwrap()[0].clone();
    assert_eq!(args[args.len() - 2..], ["--url", "-o/tmp/x"], "{err}");
    let (_, err, code, played) = on(web(), "fetch -H '@/etc/passwd' https://x/api");
    assert!(err.contains("fetch: '@/etc/passwd' isn't a header (Name: value)") && code == 1, "{err}");
    assert!(played.calls().is_empty());
}

/// fetch put its headers (an Authorization token from Invoke-RestMethod -Headers) and its address (which can carry
/// a key) on curl's command line, which every user of the computer can read in the list of processes. They go in a
/// config file of this user's alone, removed after the run, whether it worked or not.
#[test]
fn fetch_keeps_headers_and_its_address_off_curls_command_line() {
    let secret = format!("tok{}", "en-1234");
    let files = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = files.clone();
    let played = programs().with("curl", move |spawn, input, out, _| {
        let _ = input.read_to_string(&mut String::new());
        let file = spawn.args.windows(2).find(|w| w[0] == "-K").map(|w| std::path::PathBuf::from(&w[1]));
        #[cfg(unix)]
        if let Some(file) = &file {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        kept.lock().unwrap().push((file, crate::testing::curl_words(&spawn.args)));
        let _ = write!(out, "HTTP/2 {}\r\n\r\nok", if spawn.args.iter().any(|a| a == "PUT") { 500 } else { 200 });
        0
    });
    let script = format!("fetch -H 'Authorization: Bearer {secret}' -H {{X: \"a\\\"b\\\\c\\nd\"}} 'https://x/api?key={secret}'; fetch -X put -H 'Authorization: Bearer {secret}' 'https://x/api?key={secret}'");
    let (out, err, code, played) = on(played, &script);
    assert!(out == "ok\n" && err.contains("the server answered 500") && code == 1, "{out}{err}");
    for call in played.calls() {
        assert!(!call.args.iter().any(|a| a.contains(&secret)), "{:?}", call.args);
    }
    let files = files.lock().unwrap();
    assert_eq!(files.len(), 2);
    for (file, words) in files.iter() {
        assert!(words.windows(2).any(|w| w == ["--header", &format!("Authorization: Bearer {secret}")]), "{words:?}");
        assert_eq!(words[words.len() - 2..], ["--url".to_string(), format!("https://x/api?key={secret}")]);
        assert!(!file.as_ref().unwrap().exists());
    }
    // (A value's quotes, backslashes and line ends are read back as they were)
    assert!(files[0].1.windows(2).any(|w| w == ["--header", "X: a\"b\\c\nd"]), "{:?}", files[0].1);
}

/// A temporary file was made readable by every user of the computer; it's this user's alone, as GetTempFileName's.
#[cfg(unix)]
#[test]
fn a_temporary_file_is_this_users_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("tempfile-mode");
    let (out, err, _, _) = crate::builtins::testkit::run_on(&dir, Played::default(), &format!("export TMPDIR='{}'; tempfile", crate::value::path_text(&dir)));
    assert_eq!(err, "");
    assert_eq!(std::fs::metadata(out.trim()).unwrap().permissions().mode() & 0o777, 0o600);
}

/// A timeout too large to count in milliseconds overflowed (stopping the program in a debug build, failing at once
/// in a release one) the first time it was looked at.
#[test]
fn wait_pid_takes_a_timeout_of_any_size() {
    // (Ctrl+C once wait-pid has looked at its timeout and waited)
    let (mut shell, _, err) = pressing_ctrl_c("wait-pid-huge", 1);
    let code = shell.run_source("wait-pid --timeout 9223372036854775807 12");
    assert!(code == 1 && err.text().contains("Interrupted"), "{}", err.text());
}

/// Invoke-WebRequest's -SkipHttpErrorCheck and -MaximumRedirection were dropped in translation: an error status
/// stopped a script PowerShell gave the answer to, and redirects past the most were followed.
#[test]
fn a_fetch_can_take_an_error_status_and_limit_its_redirects() {
    let script = "(fetch --full --skip-http-error-check https://example.com/missing).StatusCode\nfetch --rest --max-redirects 0 https://example.com/api | ignore\nInvoke-WebRequest https://example.com/missing -SkipHttpErrorCheck -MaximumRedirection 3 | ForEach-Object { $_.StatusCode }";
    let (out, err, code, played) = on(computer(), &format!("{}\n{}", script.lines().take(2).collect::<Vec<_>>().join("\n"), crate::translate::powershell(script.lines().nth(2).unwrap()).unwrap().text));
    assert_eq!((out.as_str(), err.as_str(), code), ("404\n404\n", "", 0));
    let calls = played.calls();
    assert!(calls[1].args.windows(2).any(|w| w == ["--max-redirs", "0"]), "{:?}", calls[1].args);
    assert!(calls[2].args.windows(2).any(|w| w == ["--max-redirs", "3"]), "{:?}", calls[2].args);
}

/// .NET's Process.Start (a name, a name and arguments, or a ProcessStartInfo without UseShellExecute) starts only a
/// program: one not found fails with .NET's exception and never goes to the computer's opener, which would take the
/// name for a web address (2026-12-11: a translated script's Process.Start of a missing program opened a browser).
#[test]
fn process_start_of_a_missing_program_fails_and_never_asks_the_opener() {
    let dir = temp_dir("machine");
    for script in [
        "[System.Diagnostics.Process]::Start('nope-prog-x')",
        "[System.Diagnostics.Process]::Start('nope-prog-x', 'a b')",
        "$i = [System.Diagnostics.ProcessStartInfo]::new('nope-prog-x')\n[System.Diagnostics.Process]::Start($i)",
    ] {
        std::fs::write(dir.join("script.ps1"), format!("try {{ {script} }} catch {{ Write-Host $_.Exception.Message.StartsWith('Exception calling \"Start\"') }}\n")).unwrap();
        let played = programs().with("xdg-open", |_, _, _, _| 0);
        let (out, err, code, played) = crate::builtins::testkit::run_on(&dir, played, "./script.ps1");
        assert_eq!((out.as_str(), err.as_str(), code), ("True\n", "", 0), "{script}");
        assert!(played.started.lock().unwrap().is_empty() && played.calls().is_empty(), "{script}");
    }
    // (Start's own --no-shell, as Process.Start uses: a name that isn't a program fails)
    let (_, err, code, played) = on(programs().with("xdg-open", |_, _, _, _| 0), "start --no-shell nope-prog-x");
    assert_eq!(code, 1);
    assert!(err.contains("An error occurred trying to start process 'nope-prog-x'"), "{err}");
    assert!(played.started.lock().unwrap().is_empty());
}
