//! Translating PowerShell into Proxy Terminal's language: the PowerShell that Task Proxy's page blocks and simple
//! scripts use. What it can't translate it names, with its line, so a program can run PowerShell itself instead.

mod cmdlets;
mod emit;
mod ps_lexer;
pub mod powershell;

pub use emit::variable_name;
pub(crate) use emit::{own_variable, written_name};

/// The characters PowerShell reads as a single quote: its own and the typographic ‘ ’ ‚ ‛.
pub const PS_SINGLE_QUOTES: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'];

/// The characters PowerShell reads as a double quote: its own and the typographic “ ” „.
pub const PS_DOUBLE_QUOTES: [char; 4] = ['"', '\u{201c}', '\u{201d}', '\u{201e}'];

/// Text in PowerShell's single quotes, for PowerShell code built with a value: each of its single quotes doubled, so
/// nothing in the text can end the quotes and run as code.
pub fn ps_quoted(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for c in text.chars() {
        if PS_SINGLE_QUOTES.contains(&c) {
            quoted.push(c);
        }
        quoted.push(c);
    }
    quoted.push('\'');
    quoted
}

/// A script in Proxy Terminal's language, and the PowerShell scripts it runs by path (which a program running it
/// may check can be translated too).
#[derive(Debug, Clone, PartialEq)]
pub struct Translation {
    pub text: String,
    pub scripts: Vec<String>,
    /// The scripts it dot-sources, when their paths are written out (`$PSScriptRoot` as it is): they run as part of it
    pub sourced: Vec<String>,
    /// For each line of `text`, the PowerShell line it came from (0 when none)
    pub lines: Vec<usize>,
}

/// The first line of a script translated from PowerShell and kept as Proxy Terminal's language: a script that starts
/// with it (after a `#!` line, if it has one) runs with PowerShell's behaviors, as the `.ps1` it came from does, such as
/// writing True and False, finding a hashtable's keys in any case, and a hashtable being equal only to itself.
pub const POWERSHELL_MARK: &str = "# proxsh: powershell";

/// Whether a script's text starts with `POWERSHELL_MARK` (after a `#!` line, if it has one).
pub fn marks_powershell(text: &str) -> bool {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    let first = match lines.next() {
        Some(line) if line.starts_with("#!") => lines.next(),
        other => other,
    };
    first.is_some_and(|line| line.trim().eq_ignore_ascii_case(POWERSHELL_MARK))
}

impl Translation {
    /// The translation as a script of its own, to keep in a `.proxsh` file or a page's ` ```proxsh ` block: its text
    /// marked (`POWERSHELL_MARK`) to run with PowerShell's behaviors, as the PowerShell it came from did. The mark goes
    /// after a `#!` line, which must stay first.
    pub fn script(&self) -> String {
        match self.text.split_once('\n') {
            Some((first, rest)) if first.starts_with("#!") => format!("{first}\n{POWERSHELL_MARK}\n{rest}"),
            _ if self.text.starts_with("#!") => format!("{}\n{POWERSHELL_MARK}\n", self.text),
            _ => format!("{POWERSHELL_MARK}\n{}", self.text),
        }
    }
}

/// Something in a script that isn't translated, and its line.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub line: usize,
    pub what: String,
}

/// Why a script wasn't translated.
#[derive(Debug, Clone, PartialEq)]
pub struct Refused {
    pub problems: Vec<Problem>,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let parts: Vec<String> = self
            .problems
            .iter()
            .map(|p| if p.line > 0 { format!("line {}: {}", p.line, p.what) } else { p.what.clone() })
            .collect();
        write!(f, "{}", parts.join("; "))
    }
}

impl std::error::Error for Refused {}

/// Translates a PowerShell script or command, or says what in it can't be.
pub fn powershell(source: &str) -> Result<Translation, Refused> {
    on_own_stack(|| translate(source))
}

/// How much stack reading and writing a script may take: its nesting is limited (`ps_lexer::MOST_NESTED`), but each
/// level takes tens of kilobytes in a debug build, more than a thread's usual 2 MB holds at the limit.
const STACK: usize = 64 << 20;

/// Runs `work` on a thread of its own with `STACK` of stack (here, when no thread can be made).
pub(crate) fn on_own_stack<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    // (The work is taken by the thread when it starts, else it is still here to run)
    let slot = std::sync::Mutex::new(Some(work));
    let take = || slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().name("proxsh-translate".into()).stack_size(STACK);
        match thread.spawn_scoped(scope, || take().map(|work| work())) {
            Ok(handle) => match handle.join() {
                Ok(Some(done)) => done,
                Ok(None) => unreachable!("the thread takes the work"),
                Err(panic) => std::panic::resume_unwind(panic),
            },
            Err(_) => take().map(|work| work()).expect("the work wasn't taken"),
        }
    })
}

/// Translates a PowerShell script to run, each statement that can't be translated failing when it runs, with what
/// isn't, as PowerShell fails at a command it can't find: so a script runs as far as PowerShell would until it reaches
/// what isn't translated. It refuses only PowerShell it can't read, and what can't be put off until it runs.
pub fn powershell_to_run(source: &str) -> Result<Translation, Refused> {
    on_own_stack(|| translate_with(source, emit::Emitter::lenient()))
}

fn translate(source: &str) -> Result<Translation, Refused> {
    translate_with(source, emit::Emitter::new())
}

fn translate_with(source: &str, mut emitter: emit::Emitter) -> Result<Translation, Refused> {
    let block = powershell::parse(source).map_err(|e| Refused {
        problems: vec![Problem { line: e.line, what: format!("PowerShell it can't read ({})", e.message) }],
    })?;
    emitter.reads_bound = source.to_lowercase().split("psboundparameters").skip(1).any(|after| !after.starts_with(".containskey"));
    let Some((text, lines)) = emit::unmark(&emitter.script(&block)) else {
        return Err(Refused {
            problems: vec![Problem { line: 0, what: "its translation can't be read (a mark of its lines is out of place); this is a bug in the translator".into() }],
        });
    };
    let sourced = std::mem::take(&mut emitter.sourced);
    let (mut problems, scripts) = emitter.finish();
    problems.extend(test_drives(source));
    if !problems.is_empty() {
        return Err(Refused {
            problems: problems.into_iter().map(|(line, what)| Problem { line, what: format!("{what} isn't translated") }).collect(),
        });
    }
    if let Err(error) = crate::parser::parse(&text) {
        // (Nesting Proxy Terminal can't read is the script's, not a bug: one PowerShell level can be more than one of
        // Proxy Terminal's, so a script within the translator's own limit can be past the language's)
        if error.message.contains(&format!("nests deeper than {}", crate::parser::MAX_DEPTH)) {
            return Err(Refused {
                problems: vec![Problem { line: lines.get(error.line.saturating_sub(1)).copied().unwrap_or(0), what: format!("PowerShell nested more deeply than Proxy Terminal reads ({} levels) isn't translated", crate::parser::MAX_DEPTH) }],
            });
        }
        return Err(Refused {
            problems: vec![Problem { line: 0, what: format!("its translation can't be read ({error}); this is a bug in the translator") }],
        });
    }
    Ok(Translation { text, scripts, sourced, lines })
}

/// The lines naming Pester's TestDrive: drive, which isn't a path Proxy Terminal knows (`$TestDrive` is): a path on
/// it would be a file of that name in the folder.
fn test_drives(source: &str) -> Vec<(usize, String)> {
    if !cfg!(feature = "pester") {
        return Vec::new();
    }
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| line.to_lowercase().contains("testdrive:") && !line.trim_start().starts_with('#'))
        .map(|(i, _)| (i + 1, "Pester's TestDrive: drive (`$TestDrive` is its folder)".to_string()))
        .collect()
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_cmdlets;
#[cfg(test)]
mod tests_dotnet;
#[cfg(test)]
mod tests_language;
#[cfg(test)]
mod tests_pester;
#[cfg(test)]
mod tests_pwsh;
#[cfg(test)]
mod tests_scripts;
