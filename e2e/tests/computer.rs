//! What Proxy Terminal asks of the real computer, which the crate's own tests play: the clock, the processes, the
//! ports and addresses, and starting, waiting for and ending programs (this test program itself, started with a role).

use proxsh::computer::{self, StartIo};
use proxsh::system::{Cancel, Input, Output, RealSystem, Spawn, System};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long a test waits for the computer before it fails.
const PATIENCE: Duration = Duration::from_secs(60);

/// Waits until `done` is true, failing with `what` after a minute.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PATIENCE, "waited a minute for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A new empty folder of its own for a test.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("proxsh-e2e-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// This test program, started with these arguments and this environment (added to its own).
fn this_program(args: &[&str], env: &[(&str, String)], cancel: Option<Cancel>) -> Spawn {
    let mut whole: Vec<(String, String)> = std::env::vars().filter(|(k, _)| !k.starts_with("PROXSH_E2E_")).collect();
    whole.extend(env.iter().map(|(k, v)| (k.to_string(), v.clone())));
    Spawn {
        program: std::env::current_exe().unwrap().to_string_lossy().into_owned(),
        args: args.iter().map(|a| a.to_string()).collect(),
        cwd: std::env::temp_dir(),
        env: whole,
        cancel,
    }
}

/// The arguments that run only `role_played_by_this_program`.
const PLAY_ROLE: [&str; 4] = ["--exact", "role_played_by_this_program", "--nocapture", "--test-threads=1"];

/// Nothing, in a test run; started with `PROXSH_E2E_ROLE`, a part in a test: `parent` starts a `child` and waits for
/// it, `child` writes its process id to `PROXSH_E2E_PIDS` and waits a minute, `proxsh` runs `PROXSH_E2E_SCRIPT`.
#[test]
fn role_played_by_this_program() {
    match std::env::var("PROXSH_E2E_ROLE").as_deref() {
        Ok("parent") => {
            let pids = std::env::var("PROXSH_E2E_PIDS").unwrap();
            let child = this_program(&PLAY_ROLE, &[("PROXSH_E2E_ROLE", "child".into()), ("PROXSH_E2E_PIDS", pids)], None);
            let _ = RealSystem.run(&child, Input::Null, Output::Null, Output::Null);
        }
        Ok("child") => {
            let pids = PathBuf::from(std::env::var("PROXSH_E2E_PIDS").unwrap());
            std::fs::write(pids.with_extension("tmp"), std::process::id().to_string()).unwrap();
            std::fs::rename(pids.with_extension("tmp"), &pids).unwrap();
            std::thread::sleep(PATIENCE);
        }
        Ok("proxsh") => {
            let code = proxsh::cli::main_with(vec!["-c".into(), std::env::var("PROXSH_E2E_SCRIPT").unwrap()]);
            std::process::exit(code);
        }
        _ => {}
    }
}

/// A job stopped (or its shell let go) while it waits for a program ends the program and the programs it started,
/// instead of leaving them running.
#[test]
fn a_cancelled_run_ends_the_program_and_the_programs_it_started() {
    let dir = temp_dir("cancel");
    let pids = dir.join("child.pid");
    let cancel = Cancel::default();
    let parent = this_program(&PLAY_ROLE, &[("PROXSH_E2E_ROLE", "parent".into()), ("PROXSH_E2E_PIDS", pids.to_string_lossy().into_owned())], Some(cancel.clone()));
    let running = std::thread::spawn(move || RealSystem.run(&parent, Input::Null, Output::Null, Output::Null));
    wait_until("the child to start", || pids.exists());
    let child: u32 = std::fs::read_to_string(&pids).unwrap().trim().parse().unwrap();
    assert!(computer::processes().unwrap().iter().any(|p| p.id == child), "the child runs");
    cancel.cancel();
    let code = running.join().unwrap().unwrap();
    assert_ne!(code, 0);
    wait_until("the child to end", || !computer::processes().unwrap().iter().any(|p| p.id == child));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without a cancel, a run waits for the program's own end and gives its code.
#[test]
fn a_run_gives_the_programs_exit_code() {
    let listing = this_program(&["--list", "--format", "terse", "a_run_gives"], &[], None);
    assert_eq!(RealSystem.run(&listing, Input::Null, Output::Null, Output::Null).unwrap(), 0);
    let failing = this_program(&["--no-such-flag"], &[], Some(Cancel::default()));
    assert_ne!(RealSystem.run(&failing, Input::Null, Output::Null, Output::Null).unwrap(), 0);
}

#[test]
fn the_clock_and_the_local_offset_are_the_computers() {
    let before = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let now = computer::now_ms();
    assert!(now >= before && now - before < 60_000);
    // (Every zone is within 14 hours of UTC)
    assert!(computer::local_offset(now / 1000).abs() <= 14 * 60);
}

#[test]
fn this_process_is_listed_with_the_port_it_listens_on() {
    let me = std::process::id();
    let listed = computer::processes().unwrap();
    let mine = listed.iter().find(|p| p.id == me).expect("this process is listed");
    assert!(!mine.name.is_empty() && mine.parent > 0);
    if cfg!(unix) {
        assert!(!mine.command_line.is_empty());
    }
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let found = computer::listeners().unwrap();
    assert!(found.iter().any(|l| l.port == port && l.pid == me && l.address == "127.0.0.1"), "{found:?}");
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn this_process_is_kept_to_its_processors() {
    let me = std::process::id();
    let mask = computer::affinity(me).unwrap();
    assert!(mask != 0);
    computer::set_affinity(me, mask).unwrap();
    assert_eq!(computer::affinity(me).unwrap(), mask);
}

#[test]
fn the_computers_addresses_are_read() {
    for address in computer::addresses().unwrap() {
        let ip: std::net::IpAddr = address.address.parse().unwrap();
        assert_eq!(ip.is_ipv6(), address.v6);
        if cfg!(unix) {
            assert!(!address.interface.is_empty());
            if ip.is_loopback() {
                assert!(address.loopback);
            }
        }
    }
}

/// (A port free when asked can be taken by another test listening or connecting at once, before this one listens:
/// 2026-12-12, Publish failed on "Address already in use". Each try asks again, and a few in a row taken is no chance)
#[test]
fn a_free_port_can_be_listened_on() {
    let mut taken = Vec::new();
    for _ in 0..5 {
        let port = RealSystem.free_port().unwrap();
        assert!(port > 0);
        match std::net::TcpListener::bind(("127.0.0.1", port)) {
            Ok(_) => return,
            Err(e) => taken.push(format!("{port}: {e}")),
        }
    }
    panic!("no free port given could be listened on: {}", taken.join("; "));
}

#[test]
fn a_started_program_is_waited_for_and_its_output_kept() {
    // (This test program, which lists its tests and exits, or fails at a flag it doesn't know)
    let spawn = |args: &[&str]| this_program(args, &[], None);
    let mut listing = computer::start(&spawn(&["--list", "--format", "terse", "a_started"]), false, StartIo { capture: true, ..StartIo::default() }).unwrap();
    assert!(listing.id() > 0);
    assert_eq!(listing.wait().unwrap(), 0);
    assert_eq!(listing.wait().unwrap(), 0);
    assert_eq!(listing.try_wait().unwrap(), Some(0));
    assert!(listing.output(false).contains("a_started_program_is_waited_for_and_its_output_kept: test"));
    assert_eq!(listing.output(false), listing.output(false));
    let mut failing = computer::start(&spawn(&["--no-such-flag"]), false, StartIo { capture: true, ..StartIo::default() }).unwrap();
    let code = failing.wait().unwrap();
    assert_ne!(code, 0);
    assert_eq!(failing.try_wait().unwrap(), Some(code));
    assert!(failing.output(true).contains("no-such-flag"));
    assert_eq!(failing.output(false), "");
    let dir = temp_dir("start");
    let out = std::fs::File::create(dir.join("out.txt")).unwrap();
    let input = std::fs::File::create(dir.join("in.txt")).unwrap();
    let mut to_file = computer::start(&spawn(&["--list", "a_started"]), false, StartIo { out: Some(out), input: Some(input), ..StartIo::default() }).unwrap();
    assert_eq!(to_file.wait().unwrap(), 0);
    assert_eq!(to_file.output(false), "");
    assert!(std::fs::read_to_string(dir.join("out.txt")).unwrap().contains("a_started_program"));
    let err = std::fs::File::create(dir.join("err.txt")).unwrap();
    let mut errors = computer::start(&spawn(&["--no-such-flag"]), false, StartIo { err: Some(err), ..StartIo::default() }).unwrap();
    assert_ne!(errors.wait().unwrap(), 0);
    assert!(std::fs::read_to_string(dir.join("err.txt")).unwrap().contains("no-such-flag"));
    let missing = Spawn { program: dir.join("none").to_string_lossy().into_owned(), args: vec![], cwd: dir.clone(), env: vec![], cancel: None };
    assert!(computer::start(&missing, false, StartIo::default()).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// fetch gives curl its headers and address in a config file of this user's alone (off the command line, which every
/// user can read): the computer's own curl reads them from it as they were written, quotes and backslashes too.
#[test]
fn fetch_gives_the_computers_curl_its_headers_and_address_in_a_file() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let read = stream.read(&mut buffer).unwrap();
            assert!(read > 0, "the request ended before its headers did");
            request.extend_from_slice(&buffer[..read]);
        }
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
        String::from_utf8_lossy(&request).into_owned()
    });
    let (out, err) = (proxsh::system::Captured::default(), proxsh::system::Captured::default());
    let mut config = proxsh::Config::this_process();
    // (Straight to this computer's server, whatever proxy the environment names)
    config.env.retain(|(k, _)| !k.to_lowercase().ends_with("_proxy"));
    config.cwd = temp_dir("fetch");
    config.stdout = proxsh::Term::Writer(proxsh::system::SharedWriter::new(out.clone()));
    config.stderr = proxsh::Term::Writer(proxsh::system::SharedWriter::new(err.clone()));
    config.stdin = false;
    config.color = false;
    let mut shell = proxsh::Shell::new(config);
    let code = shell.run_source(&format!("fetch -H 'Authorization: Bearer a\"b\\c' 'http://127.0.0.1:{port}/x?key=s%20t'"));
    let request = server.join().unwrap();
    assert_eq!((out.text(), err.text(), code), ("ok\n".to_string(), String::new(), 0));
    assert!(request.starts_with("GET /x?key=s%20t HTTP/1.1\r\n"), "{request}");
    assert!(request.contains("\r\nAuthorization: Bearer a\"b\\c\r\n"), "{request}");
}

/// 2026-12-15: errors, and text printed in a color, had the terminal's color codes in a file or another program.
#[test]
fn colors_stay_out_of_output_and_errors_that_go_to_a_file() {
    let dir = temp_dir("colors");
    let (out, err) = (dir.join("out.txt"), dir.join("err.txt"));
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(PLAY_ROLE)
        .env("PROXSH_E2E_ROLE", "proxsh")
        .env("PROXSH_E2E_SCRIPT", "rm missing.txt; print -c red printed; eprint -c red said; no-such-command")
        .env_remove("NO_COLOR")
        .current_dir(&dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::fs::File::create(&out).unwrap())
        .stderr(std::fs::File::create(&err).unwrap())
        .status()
        .unwrap();
    let (out, err) = (std::fs::read_to_string(out).unwrap(), std::fs::read_to_string(err).unwrap());
    assert!(!status.success(), "{out}{err}");
    assert!(out.contains("printed\n") && !out.contains('\u{1b}'), "{out:?}");
    assert_eq!(err, "rm: missing.txt: no such file or folder\nsaid\nno-such-command: command not found\n");
}

/// 2026-12-15: a process could only be ended at once, not sent a signal, nor its group one.
#[cfg(unix)]
#[test]
fn a_signal_reaches_a_process_and_a_group() {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    for (group, signal) in [(false, 15), (true, 2)] {
        let mut child = std::process::Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
        RealSystem.signal(child.id(), group, 0).unwrap();
        RealSystem.signal(child.id(), group, signal).unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(signal), "group {group}");
    }
    assert!(RealSystem.signal(0, true, 0).is_err());
}
