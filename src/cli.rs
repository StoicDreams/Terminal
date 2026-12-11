//! The `proxsh` program's arguments: the prompt, a script, one command, or a translation.

use crate::shell::{Config, Shell};
use std::path::{Path, PathBuf};

/// The stack the shell runs on: functions and scripts calling each other go deep.
pub const STACK_SIZE: usize = 256 * 1024 * 1024;

pub const USAGE: &str = "Proxy Terminal

  proxsh                      the prompt (a script when input is piped in)
  proxsh FILE [ARGS...]       runs a script: .proxsh, or .ps1 translated from PowerShell
  proxsh -c COMMAND [ARGS]    runs a line of Proxy Terminal
  proxsh translate FILE       writes a PowerShell script in Proxy Terminal's language, marked to run as PowerShell does, or says what it can't translate
  proxsh --version            the version

PowerShell's own way of running a script works too: proxsh -NoProfile -File script.ps1 args, or -Command text.
-File runs the file as PowerShell whatever its name ends with (a .proxsh file excepted), as GitHub Actions'
`shell: proxsh -NoProfile -File {0}` needs: it writes each step to a file without one.
";

/// What the arguments ask for.
#[derive(Debug, PartialEq)]
pub enum Action {
    Prompt,
    /// A script file, run as PowerShell when `powershell` (given with -File), else as its name says
    Script { file: PathBuf, args: Vec<String>, powershell: bool },
    Command { text: String, powershell: bool, args: Vec<String> },
    Translate(PathBuf),
    Version,
    Help,
    Wrong(String),
}

/// Reads the arguments (after the program's name).
pub fn action(args: &[String]) -> Action {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let lower = arg.to_lowercase();
        match lower.as_str() {
            // PowerShell's own switches, which a program calling pwsh gives: none change what runs
            "-noprofile" | "-nop" | "-nologo" | "-noexit" | "--proxy-terminal" => i += 1,
            // (-NonInteractive: nothing is asked for, as PowerShell refuses Read-Host so)
            "-noninteractive" | "-noni" => {
                crate::shell::set_non_interactive(true);
                i += 1;
            }
            "-executionpolicy" | "-ep" => i += 2,
            // (PowerShell's -File: the file is PowerShell, named .ps1 or not, unless it's one of Proxy Terminal's own)
            "-file" | "-f" if i + 1 < args.len() => {
                let file = PathBuf::from(&args[i + 1]);
                let powershell = !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("proxsh"));
                return Action::Script { file, args: args[i + 2..].to_vec(), powershell };
            }
            "-command" => {
                return match args.get(i + 1) {
                    Some(text) => Action::Command { text: text.clone(), powershell: true, args: args[i + 2..].to_vec() },
                    None => Action::Wrong("-Command needs the command".into()),
                };
            }
            "-c" => {
                return match args.get(i + 1) {
                    Some(text) => Action::Command { text: text.clone(), powershell: false, args: args[i + 2..].to_vec() },
                    None => Action::Wrong("-c needs the command".into()),
                };
            }
            "translate" if i == 0 => {
                return match args.get(1) {
                    Some(file) => Action::Translate(PathBuf::from(file)),
                    None => Action::Wrong("translate needs a file".into()),
                };
            }
            "--version" | "-v" | "-version" => return Action::Version,
            "--help" | "-h" | "-help" | "-?" => return Action::Help,
            _ if arg.starts_with('-') => return Action::Wrong(format!("no option {arg}")),
            _ => {
                let file = PathBuf::from(arg);
                let powershell = crate::shell::is_powershell(&file);
                return Action::Script { file, args: args[i + 1..].to_vec(), powershell };
            }
        }
    }
    Action::Prompt
}

/// Runs `proxsh` with these arguments (after the program's name) and gives its exit code. A program building Proxy
/// Terminal in runs it this way too (Task Proxy does, as its own program with `--proxy-terminal`).
pub fn main_with(args: Vec<String>) -> i32 {
    // (On a thread with a deep stack: the shell's functions and scripts call each other)
    std::thread::Builder::new()
        .name("proxsh".into())
        .stack_size(STACK_SIZE)
        .spawn(move || run(action(&args), Config::this_process()))
        .ok()
        .and_then(|thread| thread.join().ok())
        .unwrap_or(1)
}

/// What `proxsh translate` writes for a PowerShell file: its translation, marked to run with PowerShell's behaviors
/// (`Translation::script`), or the exit code and why not.
pub fn translated_script(file: &Path) -> Result<String, (i32, String)> {
    let text = crate::shell::read_script(file).map_err(|error| (2, format!("{}: {error}", file.display())))?;
    crate::translate::powershell(&text).map(|translated| translated.script()).map_err(|refused| (1, format!("{} can't be translated: {refused}", file.display())))
}

/// Runs what the arguments asked for, in a shell made from `config`.
pub fn run(action: Action, config: Config) -> i32 {
    match action {
        Action::Version => {
            println!("proxsh {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Action::Help => {
            print!("{USAGE}");
            0
        }
        Action::Wrong(message) => {
            eprintln!("proxsh: {message}\n\n{USAGE}");
            2
        }
        Action::Translate(file) => match translated_script(&file) {
            Ok(script) => {
                print!("{script}");
                0
            }
            Err((code, message)) => {
                eprintln!("proxsh: {message}");
                code
            }
        },
        Action::Script { file, args, powershell } => Shell::new(config).run_file_as(&file, args, powershell),
        Action::Command { text, powershell, args } => {
            let mut shell = Shell::new(config);
            shell.set_args(args);
            if powershell {
                match crate::translate::powershell(&text) {
                    Ok(translated) => {
                        crate::value::set_powershell_text(true);
                        let code = shell.run_source(&translated.text);
                        shell.end_formatting();
                        code
                    }
                    Err(refused) => {
                        shell.write_err(&format!("proxsh: can't run this without PowerShell: {refused}"));
                        1
                    }
                }
            } else {
                shell.run_source(&text)
            }
        }
        Action::Prompt => {
            let mut shell = Shell::new(config);
            crate::repl::run(&mut shell)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{Captured, SharedWriter};
    use crate::testing::{programs, temp_dir};

    fn a(args: &[&str]) -> Action {
        action(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn arguments_ask_for_the_prompt_a_script_a_command_or_a_translation() {
        assert_eq!(a(&[]), Action::Prompt);
        assert_eq!(a(&["build.proxsh", "x", "-y"]), Action::Script { file: "build.proxsh".into(), args: vec!["x".into(), "-y".into()], powershell: false });
        assert_eq!(a(&["build.ps1"]), Action::Script { file: "build.ps1".into(), args: vec![], powershell: true });
        // (A file named without .ps1 is Proxy Terminal's unless given with -File)
        assert_eq!(a(&["step"]), Action::Script { file: "step".into(), args: vec![], powershell: false });
        assert_eq!(a(&["-c", "echo $1", "hi"]), Action::Command { text: "echo $1".into(), powershell: false, args: vec!["hi".into()] });
        assert_eq!(a(&["translate", "a.ps1"]), Action::Translate("a.ps1".into()));
        assert_eq!(a(&["--version"]), Action::Version);
        assert!(matches!(a(&["--nope"]), Action::Wrong(m) if m.contains("--nope")));
    }

    #[test]
    fn powershells_own_arguments_run_a_script_as_pwsh_would() {
        let args = ["--proxy-terminal", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-NoProfile", "-File", "/tmp/s.ps1", "-Fast"];
        assert_eq!(a(&args), Action::Script { file: "/tmp/s.ps1".into(), args: vec!["-Fast".into()], powershell: true });
        assert_eq!(a(&["-NoProfile", "-Command", "Write-Host hi"]), Action::Command { text: "Write-Host hi".into(), powershell: true, args: vec![] });
    }

    #[test]
    fn powershells_file_switch_runs_a_file_of_any_name_as_powershell() {
        assert_eq!(a(&["-NoProfile", "-File", "/tmp/step", "x"]), Action::Script { file: "/tmp/step".into(), args: vec!["x".into()], powershell: true });
        assert_eq!(a(&["-File", "build.proxsh"]), Action::Script { file: "build.proxsh".into(), args: vec![], powershell: false });
        // (GitHub Actions writes a step to a file without .ps1 and runs it with -File: it's PowerShell, exiting as
        // pwsh -File exits)
        let dir = temp_dir("cli-file");
        std::fs::write(dir.join("step"), "$x = @{ a = 1 }\nWrite-Host \"a is $($x.a), given $($args[0])\"\nexit 3\n").unwrap();
        let out = Captured::default();
        let config = Config {
            system: std::sync::Arc::new(programs()),
            env: vec![],
            cwd: dir.clone(),
            stdout: crate::shell::Term::Writer(SharedWriter::new(out.clone())),
            stderr: crate::shell::Term::Writer(SharedWriter::new(out.clone())),
            stdin: false,
            color: false,
        };
        let code = run(a(&["-NoProfile", "-File", "step", "x"]), config);
        assert_eq!((out.text().as_str(), code), ("a is 1, given x\n", 3));
    }

    /// `proxsh translate` writes the translation marked to run with PowerShell's behaviors, so a `.proxsh` kept from
    /// it runs as its `.ps1` did.
    #[test]
    fn translate_writes_the_translation_marked_as_powershell() {
        let dir = temp_dir("cli");
        std::fs::write(dir.join("a.ps1"), "Write-Output 'hi'\n").unwrap();
        std::fs::write(dir.join("bad.ps1"), "Get-Counter\n").unwrap();
        let script = translated_script(&dir.join("a.ps1")).unwrap();
        assert_eq!(script, crate::translate::powershell("Write-Output 'hi'\n").unwrap().script());
        assert!(script.starts_with(crate::translate::POWERSHELL_MARK));
        assert!(matches!(translated_script(&dir.join("bad.ps1")), Err((1, m)) if m.contains("Get-Counter isn't translated")));
        assert!(matches!(translated_script(&dir.join("missing.ps1")), Err((2, _))));
    }

    #[test]
    fn a_command_runs_in_proxy_terminal_or_translated_from_powershell() {
        let dir = temp_dir("cli");
        let out = Captured::default();
        let config = |out: &Captured| Config {
            system: std::sync::Arc::new(programs()),
            env: vec![],
            cwd: dir.clone(),
            stdout: crate::shell::Term::Writer(SharedWriter::new(out.clone())),
            stderr: crate::shell::Term::Writer(SharedWriter::new(out.clone())),
            stdin: false,
            color: false,
        };
        let code = run(Action::Command { text: "echo $1; exit 4".into(), powershell: false, args: vec!["hi".into()] }, config(&out));
        assert_eq!((out.text().as_str(), code), ("hi\n", 4));
        let out = Captured::default();
        let code = run(Action::Command { text: "Write-Host 'from PowerShell'".into(), powershell: true, args: vec![] }, config(&out));
        assert_eq!((out.text().as_str(), code), ("from PowerShell\n", 0));
        let out = Captured::default();
        let code = run(Action::Command { text: "Get-Counter".into(), powershell: true, args: vec![] }, config(&out));
        assert_eq!(code, 1);
        assert!(out.text().contains("can't run this without PowerShell: line 1: the cmdlet Get-Counter isn't translated"));
    }
}
