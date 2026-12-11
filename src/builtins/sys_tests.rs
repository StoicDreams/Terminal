//! The tests of the sys commands.

use crate::builtins::testkit::{fails, ok, run_on};
use crate::system::played::Played;
use crate::testing::{programs, run, shell_in, temp_dir};

#[test]
fn which_finds_programs_built_ins_and_functions() {
    let (out, _, code) = run(&temp_dir("sys"), "fn f() { }; which ls f git; which nothing || echo missing");
    assert_eq!(out, "ls\nf\ngit\nmissing\n");
    assert_eq!(code, 0);
}

#[test]
fn run_runs_blocks_and_commands_named_by_values() {
    let (out, _, _) = run(&temp_dir("sys"), "let tool = \"echo\"; run $tool hi; run { echo block }; [1, 2] | run { $it | count }");
    assert_eq!(out, "hi\nblock\n2\n");
}

#[test]
fn source_keeps_the_scripts_variables() {
    let dir = temp_dir("sys");
    std::fs::write(dir.join("vars.proxsh"), "let shared = 42\nfn twice(n) { $n * 2 }\n").unwrap();
    let (out, _, _) = run(&dir, "source vars.proxsh; twice $shared");
    assert_eq!(out, "84\n");
}

#[test]
fn set_turns_stopping_at_failures_on_and_off() {
    let (out, err, code) = run(&temp_dir("sys"), "rm none; echo carried-on; set stop-on-error; rm none; echo never");
    assert_eq!(out, "carried-on\n");
    assert!(err.contains("Error: rm: none: no such file or folder"), "{err}");
    assert_eq!(code, 1);
    let (out, _, code) = run(&temp_dir("sys"), "set -e; false; echo never");
    assert_eq!((out.as_str(), code), ("", 1));
    let (out, _, _) = run(&temp_dir("sys"), "set -e; false || echo handled; if false { } ; echo after");
    assert_eq!(out, "handled\nafter\n");
}

#[test]
fn help_lists_commands_and_says_how_to_use_one() {
    let (out, _, _) = run(&temp_dir("sys"), "help; ls --help");
    assert!(out.contains("  cd             Changes the folder"));
    assert!(out.ends_with("ls [-a] [-l] [-R] [-d] [--depth n] [--dirs] [--files] [--hidden] [--filter pattern] [--name] [paths]\n  Files and folders, as file values: -a with hidden ones (--hidden only those), -l in long form, -R in every folder below, -d folders named themselves rather than what they hold\n"));
}

#[test]
fn env_lists_the_environment_sorted() {
    assert_eq!(ok("export B=2; export A=1; env | where { $it =~ '^(A|B|HOME)=' } | each { $it | split = | first }"), "A\nB\nHOME\n");
}

#[test]
fn which_needs_a_name_and_finds_functions_from_powershell_modules() {
    assert!(fails("which").contains("which: needs a name"));
    let dir = temp_dir("which-module");
    std::fs::create_dir_all(dir.join("modules/Tools")).unwrap();
    std::fs::write(dir.join("modules/Tools/Tools.psm1"), "function Get-Thing { 'thing' }\n").unwrap();
    // (On a played Windows, whose `;` between the PSModulePath's folders is in no folder's path here, where Linux's
    // `:` is in each drive's on Windows)
    let windows = Played { os: "windows", ..programs() };
    let (out, err, code, _) = run_on(&dir, windows, &format!("export PSModulePath='{}'; which Get-Thing; which Get-Nothing", crate::value::path_text(&dir.join("modules"))));
    assert_eq!((out.as_str(), err.as_str(), code), ("Get-Thing\n", "", 1));
}

#[test]
fn run_runs_files_scripts_and_says_when_it_has_nothing() {
    let dir = temp_dir("run");
    std::fs::write(dir.join("hi.proxsh"), "echo \"hi $args\"\n").unwrap();
    let (out, err, code) = run(&dir, "run (stat hi.proxsh) there; run ./hi.proxsh again; run git --version; [1, 2] | run count");
    assert_eq!((out.as_str(), err.as_str(), code), ("hi there\nhi again\ngit --version\n2\n", "", 0));
    assert!(fails("run").contains("run: needs what to run"));
}

#[test]
fn source_passes_its_arguments_and_fails_for_a_file_not_there() {
    let dir = temp_dir("source");
    std::fs::write(dir.join("args.proxsh"), "let got = $args\n").unwrap();
    let (out, err, _) = run(&dir, "source args.proxsh a ([\"b\", \"c\"]); $got | join ,");
    assert_eq!((out.as_str(), err.as_str()), ("a,b,c\n", ""));
    assert!(fails("source").contains("source: needs a file"));
    assert!(fails("source missing.proxsh").contains("missing.proxsh"));
}

#[test]
fn set_lists_variables_and_takes_every_option() {
    assert_eq!(ok("let a = [1, 2]; let b = \"x\"; set | where { $it =~ '^(a|b) =' }"), "a = 1, 2\nb = x\n");
    assert_eq!(ok("set errexit; set +errexit; false; set -e; set +e; false; set stop-on-error; set +stop-on-error; rm none 2> /dev/null; set ps-colors; set +ps-colors; echo carried-on"), "carried-on\n");
    assert!(fails("set nothing").contains("set: no option 'nothing': -e, +e, stop-on-error, +stop-on-error, ps-colors or +ps-colors"));
}

/// A played computer whose waits press Ctrl+C after `after` of them, and the shell it runs, its output kept.
fn interrupted_after(name: &str, after: usize) -> (crate::shell::Shell, crate::system::Captured, crate::system::Captured, std::sync::Arc<Played>) {
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (pressed, waits) = (flag.clone(), std::sync::atomic::AtomicUsize::new(0));
    let played = std::sync::Arc::new(Played {
        on_sleep: Some(Box::new(move |_| {
            if waits.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 >= after {
                pressed.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        })),
        ..programs()
    });
    let (mut shell, out, err) = shell_in(&temp_dir(name), Played::default());
    shell.system = played.clone();
    shell.interrupted = flag;
    (shell, out, err, played)
}

#[test]
fn sleep_waits_and_stops_when_interrupted() {
    // (It waits by the computer's clock, so the played one moves on by what it waited)
    let (_, err, code, played) = run_on(&temp_dir("sleep"), Played::default(), "sleep 0.02; sleep -1; sleep (0.01)");
    assert_eq!((err.as_str(), code), ("", 0));
    assert!(played.now_ms.load(std::sync::atomic::Ordering::SeqCst) - Played::default().now_ms.load(std::sync::atomic::Ordering::SeqCst) >= 30);
    assert!(fails("sleep").contains("sleep: needs how many seconds"));
    assert!(fails("sleep soon").contains("sleep: needs how many seconds"));
    // (Ctrl+C while it waits)
    let (mut shell, out, err, _) = interrupted_after("sleep", 3);
    let code = shell.run_source("sleep 60; echo never");
    assert!(err.text().contains("Interrupted") && out.text().is_empty() && code != 0, "{}", err.text());
}

/// A wait too long to count (`sleep 1e300`, or an endless one) panicked in Duration::from_secs_f64, ending the shell.
#[test]
fn sleep_takes_a_wait_of_any_length() {
    for wait in ["1e300", "(1e300 * 1e300)"] {
        let (mut shell, out, err, _) = interrupted_after("sleep-long", 2);
        let code = shell.run_source(&format!("sleep {wait}; echo never"));
        assert!(err.text().contains("Interrupted") && out.text().is_empty() && code != 0, "{wait}: {}", err.text());
    }
}

/// Ctrl+C in a command whose errors were silenced (`sleep 60 2> /dev/null`) was dropped as its error, and the script went
/// on: an interruption isn't the command's error to silence.
#[test]
fn an_interrupt_isnt_silenced_with_a_commands_errors() {
    let (mut shell, out, err, _) = interrupted_after("sleep-silenced", 1);
    let code = shell.run_source("sleep 60 2> /dev/null; echo never");
    assert!(err.text().contains("Interrupted") && out.text().is_empty() && code != 0, "{}", err.text());
}

#[test]
fn splat_gives_a_maps_entries_and_a_lists_items_as_words() {
    let (out, err, code) = run(&temp_dir("splat"), "git (splat {name: \"x\", on: true, off: false}); git (splat ([1, 2]) 3); (splat {a: 1}).Splat | join ' '");
    assert_eq!((out.as_str(), err.as_str(), code), ("git -name x -on\ngit 1 2 3\n-a 1\n", "", 0));
}

#[test]
fn transcript_keeps_what_the_shell_writes_until_stopped() {
    let dir = temp_dir("transcript");
    let (out, err, code) = run(&dir, "transcript start logs/t.txt | ignore; echo kept; print shown; print -c red colored; transcript stop; echo not-kept; transcript start -a logs/t.txt; echo added; transcript stop");
    // (Joined part by part: the shell writes the path tidied, with the separator of the computer it runs on)
    let path = crate::value::path_text(&dir.join("logs").join("t.txt"));
    assert_eq!((out.as_str(), err.as_str(), code), (format!("kept\nshown\n\x1b[91mcolored\x1b[0m\nnot-kept\nTranscript started, output file is {path}\nadded\n").as_str(), "", 0));
    let kept = std::fs::read_to_string(dir.join("logs/t.txt")).unwrap();
    // (Kept without the terminal's colors)
    assert!(kept.contains("kept\nshown\ncolored\n") && kept.contains("added\n") && !kept.contains("not-kept"), "{kept}");
    assert!(fails("transcript stop").contains("transcript: no transcript has been started"));
    assert!(fails("transcript start").contains("transcript: start needs a file"));
    assert!(fails("transcript").contains("transcript: needs start or stop"));
    assert!(fails("transcript pause").contains("transcript: needs start or stop"));
    assert!(fails("mkdir d; transcript start d").contains("transcript: "));
    assert!(fails("transcript start /").contains("transcript: "));
}

#[test]
fn is_admin_asks_id_or_net_session() {
    let root = |uid: &'static str| Played::default().with("id", move |_, _, out, _| {
        let _ = writeln!(out, "{uid}");
        0
    });
    let dir = temp_dir("is-admin");
    assert_eq!(run_on(&dir, root("0"), "is-admin").0, "true\n");
    assert_eq!(run_on(&dir, root("1000"), "is-admin").0, "false\n");
    assert_eq!(run_on(&dir, Played::default(), "is-admin").0, "false\n");
    let net = |code: i32| Played { os: "windows", ..Played::default() }.with("net", move |spawn, _, _, _| if spawn.args == ["session"] { code } else { 9 });
    assert_eq!(run_on(&dir, net(0), "is-admin").0, "true\n");
    assert_eq!(run_on(&dir, net(2), "is-admin").0, "false\n");
}

#[test]
fn with_stop_stops_its_block_at_a_failure_and_error_fails_with_its_message() {
    let (out, err, code) = run(&temp_dir("with-stop"), "try { with-stop { rm none; echo never } } catch e { echo \"caught $e\" }; rm none; echo carried-on; with-stop { echo fine }");
    assert_eq!(code, 0);
    assert_eq!(out, "caught rm: none: no such file or folder\ncarried-on\nfine\n");
    assert!(err.contains("rm: none: no such file or folder"), "{err}");
    assert!(fails("with-stop x").contains("with-stop: needs a block"));
    let (out, err, code) = run(&temp_dir("error"), "error went wrong here; echo after; set stop-on-error; error stop; echo never");
    assert_eq!((out.as_str(), code), ("after\n", 1));
    assert!(err.contains("went wrong here\n") && err.contains("Error: stop"), "{err}");
}

#[test]
fn cpu_count_is_how_many_processors() {
    let n: usize = ok("cpu-count").trim().parse().unwrap();
    assert_eq!(n, std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1));
}

#[test]
fn host_name_comes_from_the_environment_its_file_or_hostname() {
    let dir = temp_dir("host-name");
    let named = Played { host: Some("box.example.com".into()), ..Played::default() };
    assert_eq!(run_on(&dir, named, "unset HOSTNAME; unset COMPUTERNAME; host-name").0, "box\n");
    assert_eq!(run_on(&dir, Played::default(), "export COMPUTERNAME=WIN-PC; host-name; unset COMPUTERNAME; export HOSTNAME=lin.local; host-name").0, "WIN-PC\nlin\n");
    let program = Played::default().with("hostname", |_, _, out, _| {
        let _ = writeln!(out, "asked.lan");
        0
    });
    assert_eq!(run_on(&dir, Played { host: None, ..program }, "unset HOSTNAME; host-name").0, "asked\n");
    let (_, err, code, _) = run_on(&dir, Played { host: None, ..Played::default() }, "unset HOSTNAME; host-name");
    assert!(err.contains("host-name: can't find the computer's name") && code == 1, "{err}");
    let (_, err, code, _) = run_on(&dir, Played { host: None, ..Played::default().broken("hostname") }, "unset HOSTNAME; host-name");
    assert!(err.contains("host-name: it can't be started") && code == 1, "{err}");
    let (_, err, code, _) = run_on(&dir, Played::default().broken("id"), "is-admin");
    assert!(err.contains("id: it can't be started") && code == 1, "{err}");
    let (_, err, code, _) = run_on(&dir, Played { os: "windows", ..Played::default() }.broken("net"), "is-admin");
    assert!(err.contains("net: it can't be started") && code == 1, "{err}");
}

#[test]
fn env_var_reads_sets_and_removes_this_processes_variables() {
    assert_eq!(ok("env-var --set GREET hi; env-var GREET; $env.GREET; env-var --set GREET; (env-var GREET) == null; env-var --set GREET again; env-var --set -t process GREET (null); (env-var GREET) == null"), "hi\nhi\ntrue\ntrue\n");
    // (Kept ones are Windows' alone: elsewhere there are none, and setting one does nothing)
    assert_eq!(ok("env-var --set --target User KEPT x; (env-var --target Machine KEPT) == null"), "true\n");
    assert!(fails("env-var").contains("env-var: needs a variable's name"));
    assert!(fails("env-var --target Session X").contains("env-var: no target 'session' (Process, User or Machine)"));
}

#[test]
fn env_var_on_windows_reads_through_reg_and_keeps_through_set_environment_variable() {
    let windows = || {
        Played { os: "windows", ..Played::default() }
            .with("reg", |spawn, _, out, _| match spawn.args[0].as_str() {
                "query" if spawn.args[3] == "Path" => {
                    let _ = write!(out, "\r\n{}\r\n    Path    REG_EXPAND_SZ    C:\\Tools;D:\\Bin\r\n", spawn.args[1]);
                    0
                }
                _ => 1,
            })
            .with("powershell", |spawn, _, _, _| if spawn.args[3].contains("'FAILS'") { 1 } else { 0 })
    };
    let dir = temp_dir("env-var-windows");
    let (out, err, code, played) = run_on(
        &dir,
        windows(),
        "env-var --target User Path; (env-var --target Machine Missing) == null; env-var --set --target User NEW v; env-var --set --target Machine NEW2 \"it's\"; env-var --set --target User OLD",
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("C:\\Tools;D:\\Bin\ntrue\n", "", 0));
    let calls: Vec<Vec<String>> = played.calls().into_iter().map(|c| c.args).collect();
    assert_eq!(calls[0], ["query", "HKCU\\Environment", "/v", "Path"]);
    assert_eq!(calls[1][1], "HKLM\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment");
    assert_eq!(calls[2], ["-NoProfile", "-NonInteractive", "-Command", "[Environment]::SetEnvironmentVariable('NEW', 'v', 'User')"]);
    assert_eq!(calls[3][3], "[Environment]::SetEnvironmentVariable('NEW2', 'it''s', 'Machine')");
    assert_eq!(calls[4][3], "[Environment]::SetEnvironmentVariable('OLD', $null, 'User')");
    let (_, err, code, _) = run_on(&dir, windows(), "env-var --set --target User FAILS x");
    assert!(err.contains("env-var: couldn't set FAILS for the user") && code == 1, "{err}");
    let (_, err, _, _) = run_on(&dir, Played { os: "windows", ..Played::default() }, "env-var --set --target User X y");
    assert!(err.contains("env-var: couldn't set X for the user"), "{err}");
    let broken = || Played { os: "windows", ..Played::default() }.broken("reg").broken("powershell");
    for (script, name) in [("env-var --target User X", "reg"), ("env-var --set --target User X", "powershell"), ("env-var --set --target User X y", "powershell")] {
        let (_, err, code, _) = run_on(&dir, broken(), script);
        assert!(err.contains(&format!("{name}: it can't be started")) && code == 1, "{script}: {err}");
    }
}

/// setx keeps no more than 1024 characters, so a user's Path set longer through it lost its end (and setx said only
/// a warning); the whole value is kept now.
#[test]
fn a_long_kept_variable_is_set_whole() {
    let windows = Played { os: "windows", ..Played::default() }.with("powershell", |_, _, _, _| 0).with("setx", |_, _, _, _| 0);
    let long = "C:\\Tools\\bin;".repeat(200);
    let (_, err, code, played) = run_on(&temp_dir("env-var-long"), windows, &format!("env-var --set --target User Path '{long}'"));
    assert_eq!((err.as_str(), code), ("", 0));
    let call = &played.calls()[0];
    assert_eq!(call.program, "powershell");
    assert!(call.args[3].contains(&long));
}

#[test]
fn ps_modules_lists_the_modules_on_the_powershell_module_path() {
    let dir = temp_dir("ps-modules");
    let root = dir.join("Modules");
    std::fs::create_dir_all(root.join("Alpha/1.0.0")).unwrap();
    std::fs::create_dir_all(root.join("Alpha/2.1.0")).unwrap();
    std::fs::create_dir_all(root.join("Alpha/notes")).unwrap();
    std::fs::write(root.join("Alpha/1.0.0/Alpha.psd1"), "").unwrap();
    std::fs::write(root.join("Alpha/2.1.0/Alpha.psm1"), "").unwrap();
    std::fs::create_dir_all(root.join("Beta")).unwrap();
    std::fs::write(root.join("Beta/Beta.psd1"), "@{\n  ModuleVersion = '3.2.1'\n}\n").unwrap();
    std::fs::create_dir_all(root.join("Gamma")).unwrap();
    std::fs::write(root.join("Gamma/Gamma.psd1"), "@{}\n").unwrap();
    std::fs::create_dir_all(root.join("Empty")).unwrap();
    std::fs::write(root.join("loose.txt"), "").unwrap();
    let path = crate::value::path_text(&root);
    // (On a played Windows, whose `;` between the PSModulePath's folders is in no folder's path here, where Linux's
    // `:` is in each drive's on Windows; the manifest's path is this computer's own, as the folder's is)
    let windows = Played { os: "windows", ..programs() };
    let (out, err, code, _) = run_on(
        &dir,
        windows,
        &format!("export PSModulePath='{path}'; ps-modules | each {{ \"$($it.Name) $($it.Version) $(basename $it.ModuleBase)\" }}; ps-modules be* | get Name; ps-modules --loaded | count; (ps-modules Alpha)[0].Path"),
    );
    assert_eq!(err, "");
    // (Built with Pester's runner, Pester is listed as a module of its own)
    let pester = if cfg!(feature = "pester") { "Pester 6.3.0 (built into proxsh)\n" } else { "" };
    let manifest = crate::value::path_text(&root.join("Alpha").join("2.1.0").join("Alpha.psd1"));
    assert_eq!((out.as_str(), code), (format!("Alpha 2.1.0 2.1.0\nAlpha 1.0.0 1.0.0\nBeta 3.2.1 Beta\nGamma 0.0 Gamma\n{pester}Beta\n0\n{manifest}\n").as_str(), 0));
}

#[test]
fn ps_modules_looks_in_powershells_usual_folders_when_no_path_is_set() {
    let dir = temp_dir("ps-modules-home");
    std::fs::create_dir_all(dir.join(".local/share/powershell/Modules/Mine/1.0")).unwrap();
    std::fs::write(dir.join(".local/share/powershell/Modules/Mine/1.0/Mine.psd1"), "").unwrap();
    std::fs::create_dir_all(dir.join("Documents/PowerShell/Modules/Win/1.0")).unwrap();
    std::fs::write(dir.join("Documents/PowerShell/Modules/Win/1.0/Win.psd1"), "").unwrap();
    let (out, err, _, _) = run_on(&dir, Played::default(), "unset PSModulePath; ps-modules Mine | get Name");
    assert_eq!((out.as_str(), err.as_str()), ("Mine\n", ""));
    let (out, _, _, _) = run_on(&dir, Played { os: "windows", ..Played::default() }, "unset PSModulePath; ps-modules Win | get Name");
    assert_eq!(out, "Win\n");
}

#[test]
fn ps_block_translates_powershell_into_a_block() {
    assert_eq!(ok("let b = (ps-block \"Write-Output 'from ps'\"); run $b; type-name $b"), "from ps\nScriptBlock\n");
    assert!(fails("ps-block").contains("ps-block: needs PowerShell's text"));
    assert!(fails("ps-block 'class X { [int] $N }'").contains("ps-block: line 1: the class X (only a class whose properties and methods are all static is) isn't translated"));
}

#[test]
fn clear_help_history_true_and_false() {
    assert_eq!(ok("clear"), "\x1b[H\x1b[2J\x1b[3J");
    assert_eq!(ok("help pwd"), "pwd [--ps]\n  The folder (--ps as PowerShell's PathInfo, its Path shown as a table)\n");
    assert!(fails("help nothing").contains("help: no built-in command 'nothing'"));
    let (mut shell, out, _) = shell_in(&temp_dir("history"), programs());
    shell.history = vec!["ls".into(), "cd src".into()];
    shell.run_source("history");
    assert_eq!(out.text(), "    1  ls\n    2  cd src\n");
    assert_eq!(ok("true && echo yes; false || echo no"), "yes\nno\n");
    let (out, err, code) = run(&temp_dir("false"), "false");
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 1));
}

#[test]
fn a_block_run_with_nothing_piped_sees_the_item_its_in() {
    assert_eq!(ok("[1, 2] | each { run { \"in $it\" } }; \"x\" | run { $it }"), "in 1\nin 2\nx\n");
}

/// A map with one Splat key holding a list was taken as the splat command's words wherever it came from, so data read
/// from JSON (`{"Splat": ["-r", "d"]}`) given to a command as `(expr)` became bare flags; only `splat` makes one now.
#[test]
fn data_shaped_like_a_splat_stays_data() {
    let dir = temp_dir("splat-data");
    std::fs::create_dir_all(dir.join("d/inner")).unwrap();
    let (_, _, code) = run(&dir, "let data = (from-json '{\"Splat\": [\"-r\", \"d\"]}'); rm ($data)");
    assert_eq!(code, 1);
    assert!(dir.join("d/inner").is_dir());
    let (out, err, _) = run(&dir, "git (splat ([\"--version\"]))");
    assert_eq!((out.as_str(), err.as_str()), ("git --version\n", ""));
}
