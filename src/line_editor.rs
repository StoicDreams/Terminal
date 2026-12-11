//! Typing a line at the prompt: moving through it, deleting, history with the arrows, and Tab to complete. Keys
//! are read from any input and the line drawn to any output, so the editing is tested without a terminal.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    WordLeft,
    WordRight,
    /// Ctrl and a letter
    Ctrl(char),
    Unknown,
}

/// Reads one key, as terminals send them (escape sequences for arrows and the like). None at the end of input.
pub fn read_key(input: &mut dyn Read) -> std::io::Result<Option<Key>> {
    let Some(first) = read_byte(input)? else { return Ok(None) };
    Ok(Some(match first {
        b'\r' | b'\n' => Key::Enter,
        b'\t' => Key::Tab,
        127 | 8 => Key::Backspace,
        0x1b => match read_byte(input)? {
            Some(b'[') | Some(b'O') => {
                let mut params = Vec::new();
                loop {
                    let Some(b) = read_byte(input)? else { return Ok(Some(Key::Unknown)) };
                    if b.is_ascii_digit() || b == b';' {
                        params.push(b);
                        continue;
                    }
                    let params = String::from_utf8_lossy(&params).into_owned();
                    let ctrl = params.ends_with(";5");
                    break match (b, params.as_str()) {
                        (b'A', _) => Key::Up,
                        (b'B', _) => Key::Down,
                        (b'C', _) if ctrl => Key::WordRight,
                        (b'D', _) if ctrl => Key::WordLeft,
                        (b'C', _) => Key::Right,
                        (b'D', _) => Key::Left,
                        (b'H', _) => Key::Home,
                        (b'F', _) => Key::End,
                        (b'~', "1" | "7") => Key::Home,
                        (b'~', "4" | "8") => Key::End,
                        (b'~', "3") => Key::Delete,
                        _ => Key::Unknown,
                    };
                }
            }
            Some(b'b') => Key::WordLeft,
            Some(b'f') => Key::WordRight,
            _ => Key::Unknown,
        },
        b if b < 0x20 => Key::Ctrl((b + b'a' - 1) as char),
        b => {
            // (A character of more than one byte reads the rest of it)
            let len = match b {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xF7 => 4,
                _ => 1,
            };
            let mut bytes = vec![b];
            for _ in 1..len {
                match read_byte(input)? {
                    Some(next) => bytes.push(next),
                    None => break,
                }
            }
            match String::from_utf8(bytes) {
                Ok(text) => Key::Char(text.chars().next().unwrap_or('\u{FFFD}')),
                Err(_) => Key::Unknown,
            }
        }
    }))
}

fn read_byte(input: &mut dyn Read) -> std::io::Result<Option<u8>> {
    let mut byte = [0u8];
    loop {
        match input.read(&mut byte) {
            Ok(0) => return Ok(None),
            Ok(_) => return Ok(Some(byte[0])),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

/// How reading a line ended.
#[derive(Debug, PartialEq)]
pub enum Typed {
    Line(String),
    /// Ctrl+C: the line is dropped
    Interrupted,
    /// Ctrl+D on an empty line, or the input ended
    Eof,
}

/// Completes the word before the cursor: where the word starts, and what it could be.
pub type Completer<'a> = &'a mut dyn FnMut(&str, usize) -> (usize, Vec<String>);

/// The most lines history keeps.
const MOST_HISTORY: usize = 1000;

pub struct Editor {
    pub history: Vec<String>,
    /// Where history is kept between sessions
    pub file: Option<PathBuf>,
    /// The terminal's width, for a line longer than it
    pub width: usize,
}

impl Editor {
    pub fn new(file: Option<PathBuf>) -> Self {
        let history = file.as_deref().map(read_history).unwrap_or_default();
        Self { history, file, width: 80 }
    }

    /// Adds a line to history (not a repeat of the last, nor an empty one), and keeps it in the file unless it looks
    /// like it holds a secret (as PowerShell's PSReadLine leaves such lines out of its file). The file is read again
    /// first, so lines other sessions kept aren't written over; an error is the file's, the line is remembered.
    pub fn remember(&mut self, line: &str) -> std::io::Result<()> {
        if line.trim().is_empty() || self.history.last().is_some_and(|l| l == line) {
            return Ok(());
        }
        self.history.push(line.to_string());
        if self.history.len() > MOST_HISTORY {
            let extra = self.history.len() - MOST_HISTORY;
            self.history.drain(..extra);
        }
        match &self.file {
            Some(file) if !holds_secret(line) => keep_in_file(file, line),
            _ => Ok(()),
        }
    }

    /// Reads a line, drawing it after `prompt` (which `prompt_width` columns wide) as it's typed.
    pub fn read_line(&mut self, prompt: &str, prompt_width: usize, input: &mut dyn Read, output: &mut dyn Write, complete: Completer) -> std::io::Result<Typed> {
        let mut line: Vec<char> = Vec::new();
        let mut cursor = 0;
        // Where in history the line shown is, and the line being typed before going back through it
        let mut place = self.history.len();
        let mut typed: Vec<char> = Vec::new();
        let mut last_tab = false;
        self.draw(output, prompt, prompt_width, &line, cursor)?;
        loop {
            let Some(key) = read_key(input)? else {
                return Ok(if line.is_empty() { Typed::Eof } else { Typed::Line(line.iter().collect()) });
            };
            let tab = key == Key::Tab;
            match key {
                Key::Enter => {
                    write!(output, "\r\n")?;
                    output.flush()?;
                    return Ok(Typed::Line(line.iter().collect()));
                }
                Key::Ctrl('c') => {
                    write!(output, "^C\r\n")?;
                    output.flush()?;
                    return Ok(Typed::Interrupted);
                }
                Key::Ctrl('d') if line.is_empty() => {
                    write!(output, "\r\n")?;
                    return Ok(Typed::Eof);
                }
                Key::Ctrl('d') | Key::Delete => {
                    if cursor < line.len() {
                        line.remove(cursor);
                    }
                }
                Key::Char(c) => {
                    line.insert(cursor, c);
                    cursor += 1;
                }
                Key::Backspace | Key::Ctrl('h') => {
                    if cursor > 0 {
                        cursor -= 1;
                        line.remove(cursor);
                    }
                }
                Key::Left | Key::Ctrl('b') => cursor = cursor.saturating_sub(1),
                Key::Right | Key::Ctrl('f') => cursor = (cursor + 1).min(line.len()),
                Key::Home | Key::Ctrl('a') => cursor = 0,
                Key::End | Key::Ctrl('e') => cursor = line.len(),
                Key::WordLeft => {
                    while cursor > 0 && line[cursor - 1].is_whitespace() {
                        cursor -= 1;
                    }
                    while cursor > 0 && !line[cursor - 1].is_whitespace() {
                        cursor -= 1;
                    }
                }
                Key::WordRight => {
                    while cursor < line.len() && line[cursor].is_whitespace() {
                        cursor += 1;
                    }
                    while cursor < line.len() && !line[cursor].is_whitespace() {
                        cursor += 1;
                    }
                }
                Key::Ctrl('k') => line.truncate(cursor),
                Key::Ctrl('u') => {
                    line.drain(..cursor);
                    cursor = 0;
                }
                Key::Ctrl('w') => {
                    let mut start = cursor;
                    while start > 0 && line[start - 1].is_whitespace() {
                        start -= 1;
                    }
                    while start > 0 && !line[start - 1].is_whitespace() {
                        start -= 1;
                    }
                    line.drain(start..cursor);
                    cursor = start;
                }
                Key::Ctrl('l') => write!(output, "\x1b[2J\x1b[H")?,
                Key::Up | Key::Ctrl('p') => {
                    if place > 0 {
                        if place == self.history.len() {
                            typed = line.clone();
                        }
                        place -= 1;
                        line = self.history[place].chars().collect();
                        cursor = line.len();
                    }
                }
                Key::Down | Key::Ctrl('n') => {
                    if place < self.history.len() {
                        place += 1;
                        line = if place == self.history.len() { typed.clone() } else { self.history[place].chars().collect() };
                        cursor = line.len();
                    }
                }
                Key::Tab => {
                    let text: String = line.iter().collect();
                    let byte_cursor: usize = line[..cursor].iter().map(|c| c.len_utf8()).sum();
                    let (start, options) = complete(&text, byte_cursor);
                    let start_char = text[..start.min(text.len())].chars().count();
                    let word: String = line[start_char..cursor].iter().collect();
                    let common = common_prefix(&options);
                    if common.chars().count() > word.chars().count() {
                        let rest: Vec<char> = common.chars().skip(word.chars().count()).collect();
                        for (i, c) in rest.iter().enumerate() {
                            line.insert(cursor + i, *c);
                        }
                        cursor += rest.len();
                        if options.len() == 1 && !common.ends_with('/') && !common.ends_with('\\') {
                            line.insert(cursor, ' ');
                            cursor += 1;
                        }
                    } else if options.len() > 1 && last_tab {
                        write!(output, "\r\n{}\r\n", options.join("  "))?;
                    }
                }
                _ => {}
            }
            last_tab = tab;
            self.draw(output, prompt, prompt_width, &line, cursor)?;
        }
    }

    /// The prompt and the line, the cursor where it is; a line wider than the terminal scrolls.
    fn draw(&self, output: &mut dyn Write, prompt: &str, prompt_width: usize, line: &[char], cursor: usize) -> std::io::Result<()> {
        let room = self.width.saturating_sub(prompt_width + 1).max(10);
        let start = if cursor >= room { cursor + 1 - room } else { 0 };
        let shown: String = line.iter().skip(start).take(room).collect();
        let column = prompt_width + (cursor - start);
        write!(output, "\r{prompt}{shown}\x1b[K\r")?;
        if column > 0 {
            write!(output, "\x1b[{column}C")?;
        }
        output.flush()
    }
}

/// Whether a line names something secret (a password, token, API key or secret, or plain text made secure), so it
/// isn't written to the history file: PSReadLine's rule.
fn holds_secret(line: &str) -> bool {
    let lower = line.to_lowercase();
    ["password", "asplaintext", "token", "apikey", "secret"].iter().any(|word| lower.contains(word))
}

/// The lines a history file keeps, one a line, with `\n` for a line break and `\\` for a backslash.
fn read_history(file: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(file) else { return Vec::new() };
    text.lines()
        .map(|line| {
            let mut out = String::with_capacity(line.len());
            let mut chars = line.chars();
            while let Some(c) = chars.next() {
                match (c, chars.clone().next()) {
                    ('\\', Some('n')) => {
                        out.push('\n');
                        chars.next();
                    }
                    ('\\', Some('\\')) => {
                        out.push('\\');
                        chars.next();
                    }
                    _ => out.push(c),
                }
            }
            out
        })
        .collect()
}

/// Adds a line to the history file, as it is now, written whole to a file of its own and moved into place (so a
/// failed write leaves the old one), readable only by its owner: history holds what was typed.
fn keep_in_file(file: &Path, line: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut lines = read_history(file);
    if lines.last().is_none_or(|last| last != line) {
        lines.push(line.to_string());
    }
    let extra = lines.len().saturating_sub(MOST_HISTORY);
    let text: String = lines[extra..].iter().map(|l| format!("{}\n", l.replace('\\', "\\\\").replace('\n', "\\n"))).collect();
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.new", std::process::id()));
    let fresh = file.with_file_name(name);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&fresh).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    match written.and_then(|()| std::fs::rename(&fresh, file)) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&fresh);
            Err(e)
        }
    }
}

/// The longest start every option shares.
fn common_prefix(options: &[String]) -> String {
    let Some(first) = options.first() else { return String::new() };
    let mut prefix: Vec<char> = first.chars().collect();
    for option in &options[1..] {
        let same = prefix.iter().zip(option.chars()).take_while(|(a, b)| **a == *b).count();
        prefix.truncate(same);
    }
    prefix.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(editor: &mut Editor, keys: &str) -> (Typed, String) {
        let mut input = std::io::Cursor::new(keys.as_bytes().to_vec());
        let mut output = Vec::new();
        let mut complete = |line: &str, cursor: usize| {
            let start = line[..cursor].rfind(' ').map(|i| i + 1).unwrap_or(0);
            let word = &line[start..cursor];
            let options: Vec<String> = ["cargo", "cat", "cd"].iter().filter(|o| o.starts_with(word)).map(|o| o.to_string()).collect();
            (start, options)
        };
        let result = editor.read_line("> ", 2, &mut input, &mut output, &mut complete).unwrap();
        (result, String::from_utf8_lossy(&output).into_owned())
    }

    #[test]
    fn keys_are_read_from_their_sequences() {
        let mut input = std::io::Cursor::new(b"\x1b[A\x1b[1;5C\x1b[3~\x01\xc3\xa9\x7f".to_vec());
        let keys: Vec<Key> = std::iter::from_fn(|| read_key(&mut input).unwrap()).collect();
        assert_eq!(keys, [Key::Up, Key::WordRight, Key::Delete, Key::Ctrl('a'), Key::Char('é'), Key::Backspace]);
    }

    #[test]
    fn typing_moving_and_deleting() {
        let mut editor = Editor::new(None);
        // "helo", left, "l", end, " wrld", ctrl+w, "world", home, delete, "H"
        let (result, _) = typed(&mut editor, "helo\x1b[Dl\x1b[F wrld\x17world\x01\x1b[3~H\r");
        assert_eq!(result, Typed::Line("Hello world".into()));
    }

    #[test]
    fn history_goes_back_and_forward_and_keeps_what_was_typed() {
        let mut editor = Editor::new(None);
        editor.remember("first").unwrap();
        editor.remember("second").unwrap();
        editor.remember("second").unwrap();
        assert_eq!(editor.history, ["first", "second"]);
        let (result, _) = typed(&mut editor, "new\x1b[A\x1b[A\x1b[B\x1b[B!\r");
        assert_eq!(result, Typed::Line("new!".into()));
        let (result, _) = typed(&mut editor, "\x1b[A\x1b[A\r");
        assert_eq!(result, Typed::Line("first".into()));
    }

    #[test]
    fn ctrl_c_drops_the_line_and_ctrl_d_ends_input() {
        let mut editor = Editor::new(None);
        assert_eq!(typed(&mut editor, "abc\x03").0, Typed::Interrupted);
        assert_eq!(typed(&mut editor, "\x04").0, Typed::Eof);
        assert_eq!(typed(&mut editor, "ab").0, Typed::Line("ab".into()));
    }

    #[test]
    fn tab_completes_what_every_option_shares_and_then_lists_them() {
        let mut editor = Editor::new(None);
        assert_eq!(typed(&mut editor, "car\t\r").0, Typed::Line("cargo ".into()));
        let (result, output) = typed(&mut editor, "c\t\t\r");
        assert_eq!(result, Typed::Line("c".into()));
        assert!(output.contains("cargo  cat  cd"), "{output:?}");
    }

    #[test]
    fn history_is_kept_in_its_file() {
        let dir = crate::testing::temp_dir("history");
        let file = dir.join("proxsh/history");
        let mut editor = Editor::new(Some(file.clone()));
        editor.remember("echo one").unwrap();
        editor.remember("if true {\n}").unwrap();
        let again = Editor::new(Some(file));
        assert_eq!(again.history, ["echo one", "if true {\n}"]);
    }

    #[test]
    fn history_keeps_backslashes_as_typed() {
        // (A typed \n, as in a Windows path, once came back as a line break)
        let file = crate::testing::temp_dir("history").join("history");
        let mut editor = Editor::new(Some(file.clone()));
        for line in [r"cd C:\new\temp", r"echo a\\nb", "two\nlines\\"] {
            editor.remember(line).unwrap();
        }
        assert_eq!(Editor::new(Some(file)).history, [r"cd C:\new\temp", r"echo a\\nb", "two\nlines\\"]);
    }

    #[test]
    fn history_from_two_sessions_is_kept_and_secrets_stay_out_of_the_file() {
        let file = crate::testing::temp_dir("history").join("history");
        let mut one = Editor::new(Some(file.clone()));
        let mut two = Editor::new(Some(file.clone()));
        one.remember("echo one").unwrap();
        two.remember("echo two").unwrap();
        two.remember("let ApiKey = 'abc'").unwrap();
        assert_eq!(two.history, ["echo two", "let ApiKey = 'abc'"]);
        assert_eq!(Editor::new(Some(file.clone())).history, ["echo one", "echo two"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let dir = file.parent().unwrap();
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    }

    #[test]
    fn a_history_file_that_cant_be_written_says_so() {
        let dir = crate::testing::temp_dir("history");
        std::fs::create_dir_all(dir.join("history")).unwrap();
        let mut editor = Editor::new(Some(dir.join("history")));
        assert!(editor.remember("echo one").is_err());
        assert_eq!(editor.history, ["echo one"]);
    }

    #[test]
    fn a_long_line_scrolls_to_keep_the_cursor_in_view() {
        let mut editor = Editor::new(None);
        editor.width = 20;
        let (_, output) = typed(&mut editor, &format!("{}\r", "x".repeat(40)));
        let last = output.rsplit("\r> ").next().unwrap();
        assert!(last.starts_with(&format!("{}\x1b[K", "x".repeat(16))), "{last:?}");
    }
}
