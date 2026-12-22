//! Proxy Terminal: a shell for Linux, macOS and Windows with its own language (commands named as people already know
//! them, with values passed between them), built-in commands written in Rust, and a translator from PowerShell.
//!
//! Run a script:
//!
//! ```
//! use proxsh::{Config, Shell, Term};
//! use proxsh::system::{Captured, SharedWriter};
//!
//! let output = Captured::default();
//! let mut config = Config::this_process();
//! config.stdout = Term::Writer(SharedWriter::new(output.clone()));
//! let mut shell = Shell::new(config);
//! let code = shell.run_source("let name = \"world\"\necho \"Hello, $name\"");
//! assert_eq!((code, output.text().as_str()), (0, "Hello, world\n"));
//! ```
//!
//! Translate PowerShell:
//!
//! ```
//! let translated = proxsh::translate::powershell("Write-Host 'Done' -ForegroundColor Green").unwrap();
//! assert_eq!(translated.text, "print -c green \"Done\"\n");
//! ```

pub mod ast;
pub mod builtins;
pub mod cli;
pub mod clock;
pub mod computer;
pub mod glob;
pub mod hash;
pub mod json;
pub mod lexer;
pub mod line_editor;
pub mod parser;
pub mod paths;
#[cfg(feature = "pester")]
pub mod pester;
pub mod ps_format;
pub mod regex;
pub mod repl;
pub mod shell;
pub mod system;
mod term;
pub mod translate;
pub mod value;

pub use shell::{Config, Out, Shell, Term};

#[cfg(test)]
pub(crate) mod testing {
    //! What the tests share: a shell in a temporary folder on a played computer, its output kept.

    use crate::shell::{Config, Shell, Term};
    use crate::system::played::Played;
    use crate::system::{Captured, SharedWriter};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The folders a test's thread was given, removed as the thread ends (each run of the tests left hundreds behind).
    #[derive(Default)]
    struct Given(Vec<PathBuf>);

    impl Drop for Given {
        fn drop(&mut self) {
            for dir in &self.0 {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    thread_local! {
        static GIVEN: std::cell::RefCell<Given> = std::cell::RefCell::default();
    }

    /// A new empty folder of its own for a test, removed when the test ends.
    pub fn temp_dir(name: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir()
            .join(format!("proxsh-test-{}-{name}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        GIVEN.with(|given| given.borrow_mut().0.push(dir.clone()));
        // (The real path, as the shell's folder: macOS's temporary folder is behind a link. Windows gives it as a
        // verbatim path, `\\?\C:\...`, which takes no `/` between names, where a shell's folder is `C:\...`:
        // 2026-12-10, a script's "$PWD/" named no folder there)
        let real = dir.canonicalize().unwrap();
        let text = crate::value::path_text(&real);
        match text.strip_prefix(r"\\?\") {
            Some(drive) if drive.as_bytes().get(1) == Some(&b':') => PathBuf::from(drive),
            _ => real,
        }
    }

    #[test]
    fn a_tests_folder_is_gone_once_it_ends() {
        let dir = std::thread::spawn(|| {
            let dir = temp_dir("gone");
            std::fs::write(dir.join("a.txt"), "a").unwrap();
            assert!(dir.is_dir());
            dir
        })
        .join()
        .unwrap();
        assert!(!dir.exists());
    }

    /// The played computer's programs: `git` says its arguments, `fail` exits with its first, `upper` capitalizes its
    /// input, `both` writes to its output and errors.
    pub fn programs() -> Played {
        Played::default()
            .with("git", |spawn, _, out, _| {
                let _ = writeln!(out, "git {}", spawn.args.join(" "));
                0
            })
            .with("fail", |spawn, _, _, err| {
                let _ = writeln!(err, "failing");
                spawn.args.first().and_then(|a| a.parse().ok()).unwrap_or(1)
            })
            .with("upper", |_, input, out, _| {
                let mut text = String::new();
                let _ = input.read_to_string(&mut text);
                let _ = out.write_all(text.to_uppercase().as_bytes());
                0
            })
            .with("both", |_, _, out, err| {
                let _ = writeln!(out, "to-out");
                let _ = writeln!(err, "to-err");
                0
            })
    }

    /// A played curl's arguments as curl reads them: each `-K file` replaced by the options in that file as
    /// `--name value` (read while the program runs: the command removes the file after).
    pub fn curl_words(args: &[String]) -> Vec<String> {
        let mut words = Vec::new();
        let mut at = args.iter();
        while let Some(word) = at.next() {
            if word != "-K" {
                words.push(word.clone());
                continue;
            }
            let text = std::fs::read_to_string(at.next().expect("-K's file")).expect("curl's config file");
            for line in text.lines() {
                let (name, quoted) = line.split_once(" = ").expect("name = \"value\"");
                let quoted = quoted.strip_prefix('"').and_then(|q| q.strip_suffix('"')).expect("a quoted value");
                let mut value = String::new();
                let mut chars = quoted.chars();
                while let Some(c) = chars.next() {
                    if c != '\\' {
                        value.push(c);
                        continue;
                    }
                    value.push(match chars.next().expect("an escaped character") {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        'v' => '\u{b}',
                        other => other,
                    });
                }
                words.push(format!("--{name}"));
                words.push(value);
            }
        }
        words
    }

    pub fn shell_in(dir: &Path, system: Played) -> (Shell, Captured, Captured) {
        let (out, err) = (Captured::default(), Captured::default());
        let config = Config {
            system: Arc::new(system),
            env: vec![
                ("HOME".into(), crate::value::path_text(dir)),
                ("PATH".into(), "/played/bin".into()),
                ("TMPDIR".into(), "/tmp-for-tests".into()),
            ],
            cwd: dir.to_path_buf(),
            stdout: Term::Writer(SharedWriter::new(out.clone())),
            stderr: Term::Writer(SharedWriter::new(err.clone())),
            stdin: false,
            color: false,
        };
        (Shell::new(config), out, err)
    }

    /// Runs a script in `dir`, giving its output, errors and exit code.
    pub fn run(dir: &Path, script: &str) -> (String, String, i32) {
        let (dir, script) = (dir.to_path_buf(), script.to_string());
        // (On a thread with the stack the program gives the shell, for functions that call each other deeply)
        std::thread::Builder::new()
            .stack_size(crate::cli::STACK_SIZE)
            .spawn(move || {
                let (mut shell, out, err) = shell_in(&dir, programs());
                let code = shell.run_source(&script);
                (out.text(), err.text(), code)
            })
            .unwrap()
            .join()
            .unwrap()
    }
}
