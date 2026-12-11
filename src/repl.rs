//! The interactive prompt: lines typed, run as they're finished (a line left open, as `if x {`, asks for more),
//! with history kept between sessions.

use crate::line_editor::{Editor, Typed};
use crate::shell::Shell;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Where history is kept: the computer's own folder for program data.
pub fn history_file(shell: &Shell) -> Option<PathBuf> {
    let home = shell.home()?;
    let base = if cfg!(windows) {
        shell.env_var("APPDATA").map(PathBuf::from).unwrap_or_else(|| home.join("AppData/Roaming"))
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        shell.env_var("XDG_DATA_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"))
    };
    Some(base.join("proxsh").join("history"))
}

/// The prompt: the folder (home as ~, and only its last two parts when it's long), and `>` after it, red when the
/// last command failed.
pub fn prompt(shell: &Shell) -> (String, usize) {
    let mut shown = short_path(&shell.cwd, shell.home().as_deref());
    if shown.chars().count() > 40 {
        let parts: Vec<&str> = shown.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        if parts.len() > 2 {
            shown = format!("…/{}", parts[parts.len() - 2..].join("/"));
        }
    }
    let width = shown.chars().count() + 3;
    let mark = if shell.status == 0 { "\x1b[32m>\x1b[0m" } else { "\x1b[31m>\x1b[0m" };
    (format!("\x1b[36m{shown}\x1b[0m {mark} "), width)
}

/// What a word at the cursor could be: a command (first word) or a path.
pub fn complete(shell: &Shell, line: &str, cursor: usize) -> (usize, Vec<String>) {
    let before = &line[..cursor.min(line.len())];
    let start = before.rfind([' ', '\t', '(', '|', ';']).map(|i| i + 1).unwrap_or(0);
    let word = &before[start..];
    let first = before[..start].trim_end().is_empty() || before[..start].trim_end().ends_with(['|', ';', '(']);
    let mut options = Vec::new();
    if first && !word.contains(['/', '\\']) {
        options.extend(crate::builtins::all().map(|c| c.name.to_string()));
        options.extend(shell.function_names());
        let separator = if cfg!(windows) { ';' } else { ':' };
        for dir in shell.env_var("PATH").unwrap_or_default().split(separator) {
            if let Ok(entries) = std::fs::read_dir(dir) {
                options.extend(entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()));
            }
        }
        options.retain(|o| o.starts_with(word));
    }
    // Paths, from the folder the word names
    let (dir_part, name_part) = match word.rfind(['/', '\\']) {
        Some(i) => (&word[..=i], &word[i + 1..]),
        None => ("", word),
    };
    let dir = shell.path(if dir_part.is_empty() { "." } else { dir_part });
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(name_part) && (!name.starts_with('.') || name_part.starts_with('.')) {
                let slash = if entry.path().is_dir() { "/" } else { "" };
                options.push(format!("{dir_part}{name}{slash}"));
            }
        }
    }
    options.sort();
    options.dedup();
    (start, options)
}

/// Runs the prompt until `exit` or the end of input, giving the exit code.
pub fn run(shell: &mut Shell) -> i32 {
    if !crate::term::is_terminal() {
        // (Piped in: the whole input is a script)
        let mut text = String::new();
        if std::io::stdin().read_to_string(&mut text).is_err() {
            return 1;
        }
        return shell.run_source(&text);
    }
    crate::term::catch_interrupts(shell.interrupted.clone());
    let mut editor = Editor::new(history_file(shell));
    shell.history = editor.history.clone();
    let mut pending = String::new();
    loop {
        editor.width = crate::term::width();
        let (prompt_text, width) = if pending.is_empty() { prompt(shell) } else { ("... ".to_string(), 4) };
        let typed = {
            let Some(_raw) = crate::term::raw() else { return shell.run_source("") };
            let mut stdin = std::io::stdin().lock();
            let mut stdout = std::io::stdout().lock();
            let shell_ref: &Shell = shell;
            let mut completer = |line: &str, cursor: usize| complete(shell_ref, line, cursor);
            editor.read_line(&prompt_text, width, &mut stdin, &mut stdout, &mut completer)
        };
        match typed {
            Ok(Typed::Line(line)) => {
                pending.push_str(&line);
                match crate::parser::parse(&pending) {
                    Err(error) if error.incomplete => {
                        pending.push('\n');
                        continue;
                    }
                    Err(error) => {
                        shell.write_err(&format!("proxsh: {error}"));
                        shell.status = 2;
                    }
                    Ok(block) => {
                        if let Err(error) = editor.remember(&pending) {
                            shell.write_err(&format!("proxsh: history wasn't saved: {error}"));
                        }
                        shell.history = editor.history.clone();
                        shell.interrupted.store(false, std::sync::atomic::Ordering::SeqCst);
                        if let Some(code) = shell.run_interactive(&block) {
                            return code;
                        }
                    }
                }
                pending.clear();
            }
            Ok(Typed::Interrupted) => {
                pending.clear();
                shell.status = 130;
            }
            Ok(Typed::Eof) => {
                let _ = writeln!(std::io::stdout());
                return shell.status;
            }
            Err(error) => {
                shell.write_err(&format!("proxsh: can't read the terminal: {error}"));
                return 1;
            }
        }
    }
}

/// A folder's path shortened with ~ for home, as the prompt shows it.
pub fn short_path(path: &Path, home: Option<&Path>) -> String {
    match home {
        Some(home) if path == home => "~".into(),
        Some(home) => match path.strip_prefix(home) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        },
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{programs, shell_in, temp_dir};

    #[test]
    fn the_prompt_shows_the_folder_from_home_and_whether_the_last_command_failed() {
        let dir = temp_dir("repl");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let (mut shell, _, _) = shell_in(&dir, programs());
        let (text, width) = prompt(&shell);
        assert_eq!((text.as_str(), width), ("\x1b[36m~\x1b[0m \x1b[32m>\x1b[0m ", 4));
        shell.run_source("cd src; false");
        let (text, _) = prompt(&shell);
        assert!(text.contains("~/src") && text.contains("\x1b[31m>"), "{text:?}");
        std::fs::create_dir_all(dir.join("a-rather-long-folder-name/and-another-long-one/inner")).unwrap();
        shell.run_source("cd ../a-rather-long-folder-name/and-another-long-one/inner");
        let (text, width) = prompt(&shell);
        assert!(text.starts_with("\x1b[36m…/and-another-long-one/inner\x1b[0m"), "{text:?}");
        assert_eq!(width, "…/and-another-long-one/inner".chars().count() + 3);
    }

    #[test]
    fn tab_offers_commands_first_and_paths_after() {
        let dir = temp_dir("repl");
        std::fs::create_dir_all(dir.join("src/inner")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "").unwrap();
        let (mut shell, _, _) = shell_in(&dir, programs());
        shell.run_source("fn deploy() { }");
        assert_eq!(complete(&shell, "dep", 3), (0, vec!["deploy".to_string()]));
        assert_eq!(complete(&shell, "cat src/m", 9), (4, vec!["src/main.rs".to_string()]));
        assert_eq!(complete(&shell, "ls s", 4), (3, vec!["src/".to_string()]));
        assert_eq!(complete(&shell, "echo x | tri", 12).1, ["trim", "trim-end", "trim-start"]);
    }

    #[test]
    fn history_lives_in_the_computers_folder_for_program_data() {
        let dir = temp_dir("repl");
        let (shell, _, _) = shell_in(&dir, programs());
        let file = history_file(&shell).unwrap();
        assert!(file.ends_with("proxsh/history") && file.starts_with(&dir), "{}", file.display());
    }

    #[test]
    fn paths_are_shortened_from_home() {
        assert_eq!(short_path(Path::new("/home/a"), Some(Path::new("/home/a"))), "~");
        assert_eq!(short_path(Path::new("/home/a/src"), Some(Path::new("/home/a"))), "~/src");
        assert_eq!(short_path(Path::new("/tmp"), Some(Path::new("/home/a"))), "/tmp");
    }
}
