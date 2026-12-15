//! Invoke-Pester: the test files found, discovered and run, what Pester writes on the screen as they run, and the
//! results it passes back.

use super::{BlockNode, Failure, FileNode, Item, Outcome, Runner, TestNode, failure_of, mock, set_data, with_runner};
use crate::builtins::{Args, Call};
use crate::shell::{Flow, Out, Res, Shell};
use crate::value::{Map, MapKind, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// How much Invoke-Pester writes: nothing, failures and the summary, or every block and test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verbosity {
    None,
    Normal,
    Detailed,
}

/// The settings a run takes from its configuration (or Invoke-Pester's own parameters).
#[derive(Debug)]
struct Settings {
    paths: Vec<String>,
    exclude: Vec<String>,
    full_names: Vec<String>,
    lines: Vec<String>,
    verbosity: Verbosity,
    pass_thru: bool,
    skip_run: bool,
    exit: bool,
    throw: bool,
}

/// A configuration as New-PesterConfiguration makes it: the sections and settings the runner reads, at Pester's
/// defaults (and those it doesn't, so a script setting one is known to ask for what the runner hasn't).
fn defaults() -> Map {
    let section = |pairs: Vec<(&str, Value)>| {
        let mut map = Map::new();
        for (k, v) in pairs {
            map.insert(k, v);
        }
        Value::map(map)
    };
    let none = || Value::list(Vec::new());
    let mut config = Map::new();
    config.insert(
        "Run",
        section(vec![
            ("Path", Value::list(vec![Value::Str(".".into())])),
            ("ExcludePath", none()),
            ("ScriptBlock", none()),
            ("Container", none()),
            ("TestExtension", Value::Str(".Tests.ps1".into())),
            ("Exit", Value::Bool(false)),
            ("Throw", Value::Bool(false)),
            ("PassThru", Value::Bool(false)),
            ("SkipRun", Value::Bool(false)),
            ("SkipRemainingOnFailure", Value::Str("None".into())),
            ("FailOnNullOrEmptyForEach", Value::Bool(true)),
        ]),
    );
    config.insert("Filter", section(vec![("Tag", none()), ("ExcludeTag", none()), ("Line", none()), ("ExcludeLine", none()), ("FullName", none())]));
    config.insert("CodeCoverage", section(vec![("Enabled", Value::Bool(false))]));
    config.insert("TestResult", section(vec![("Enabled", Value::Bool(false))]));
    config.insert("Should", section(vec![("ErrorAction", Value::Str("Stop".into())), ("DisableV5", Value::Bool(false))]));
    config.insert("Debug", section(vec![("ShowFullErrors", Value::Bool(false)), ("WriteDebugMessages", Value::Bool(false)), ("ShowNavigationMarkers", Value::Bool(false))]));
    config.insert(
        "Output",
        section(vec![
            ("Verbosity", Value::Str("Normal".into())),
            ("StackTraceVerbosity", Value::Str("Filtered".into())),
            ("CIFormat", Value::Str("Auto".into())),
            ("RenderMode", Value::Str("Auto".into())),
        ]),
    );
    config.insert("TestDrive", section(vec![("Enabled", Value::Bool(true))]));
    config.insert("TestRegistry", section(vec![("Enabled", Value::Bool(true))]));
    config
}

/// The settings the runner follows; any other set apart from its default is one it hasn't.
const FOLLOWED: &[&str] = &[
    "Run.Path",
    "Run.ExcludePath",
    "Run.Exit",
    "Run.Throw",
    "Run.PassThru",
    "Run.SkipRun",
    "Filter.Line",
    "Filter.FullName",
    "Output.Verbosity",
    "Output.StackTraceVerbosity",
    "Output.CIFormat",
    "Output.RenderMode",
    "TestDrive.Enabled",
    "TestRegistry.Enabled",
    "Debug.ShowFullErrors",
];

/// `pester-config [settings]`: New-PesterConfiguration, with the sections and settings of a hashtable (-Hashtable)
/// set over Pester's defaults.
pub fn config(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut config = defaults();
    if let Some(Value::Map(given)) = call.args.first() {
        for (section, settings) in &given.borrow().0 {
            let Value::Map(settings) = settings else {
                return Err(Flow::Error(format!("New-PesterConfiguration: {section} needs settings in a hashtable")));
            };
            let key = config.keys().find(|k| k.eq_ignore_ascii_case(section)).cloned().unwrap_or_else(|| section.clone());
            let mut held = match config.get(&key) {
                Some(Value::Map(held)) => held.borrow().clone(),
                _ => Map::new(),
            };
            for (name, value) in &settings.borrow().0 {
                let name = held.keys().find(|k| k.eq_ignore_ascii_case(name)).cloned().unwrap_or_else(|| name.clone());
                held.insert(name, value.clone());
            }
            config.insert(key, Value::map(held));
        }
    }
    shell.emit(out, Value::map(config));
    Ok(())
}

/// A setting of a configuration (a section's, by name in any case), its `.Value` when it was set as Pester's own.
fn setting(config: &Map, section: &str, name: &str) -> Value {
    let value = match config.get_loose(section) {
        Some(Value::Map(settings)) => settings.borrow().get_loose(name).cloned().unwrap_or_default(),
        _ => Value::Null,
    };
    match value {
        Value::Map(map) if map.borrow().get_loose("Value").is_some() => map.borrow().get_loose("Value").cloned().unwrap_or_default(),
        other => other,
    }
}

fn texts(value: Value) -> Vec<String> {
    match value {
        Value::Null => Vec::new(),
        other => other.into_items().iter().map(Value::to_text).filter(|t| !t.is_empty()).collect(),
    }
}

/// The settings a configuration asks for that the runner hasn't, by name.
fn not_followed(config: &Map) -> Vec<String> {
    let defaults = defaults();
    let mut found = Vec::new();
    for (section, settings) in &config.0 {
        let Value::Map(settings) = settings else { continue };
        for (name, _) in &settings.borrow().0 {
            let full = format!("{section}.{name}");
            if FOLLOWED.iter().any(|f| f.eq_ignore_ascii_case(&full)) {
                continue;
            }
            let given = setting(config, section, name);
            let default = setting(&defaults, section, name);
            if !crate::value::equals(&given, &default) && !(matches!(given, Value::Null) && matches!(&default, Value::List(l) if l.borrow().is_empty())) {
                found.push(full);
            }
        }
    }
    let verbosity = setting(config, "Output", "Verbosity").to_text().to_lowercase();
    if !matches!(verbosity.as_str(), "" | "none" | "normal" | "detailed") {
        found.push(format!("Output.Verbosity {}", setting(config, "Output", "Verbosity").to_text()));
    }
    found
}

fn settings(config: &Map) -> Settings {
    let verbosity = match setting(config, "Output", "Verbosity").to_text().to_lowercase().as_str() {
        "none" => Verbosity::None,
        "detailed" => Verbosity::Detailed,
        _ => Verbosity::Normal,
    };
    let paths = texts(setting(config, "Run", "Path"));
    Settings {
        paths: if paths.is_empty() { vec![".".into()] } else { paths },
        exclude: texts(setting(config, "Run", "ExcludePath")),
        full_names: texts(setting(config, "Filter", "FullName")),
        lines: texts(setting(config, "Filter", "Line")),
        verbosity,
        pass_thru: setting(config, "Run", "PassThru").truthy(),
        skip_run: setting(config, "Run", "SkipRun").truthy(),
        exit: setting(config, "Run", "Exit").truthy(),
        throw: setting(config, "Run", "Throw").truthy(),
    }
}

/// `pester-invoke [--configuration config] [--path paths] [--exclude-path paths] [--output verbosity] [--passthru]
/// [--full-name names]`: Invoke-Pester.
pub fn invoke(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("pester-invoke", call.args, &call.bare, &["configuration=", "path=*", "exclude-path=*", "output=", "passthru", "full-name=*"])?;
    let mut config = match args.value("configuration") {
        Some(Value::Map(config)) => config.borrow().clone(),
        Some(other) => return Err(Flow::Error(format!("Invoke-Pester: -Configuration needs New-PesterConfiguration's, not a {}", other.type_name()))),
        None => defaults(),
    };
    let mut put = |section: &str, name: &str, value: Value| put_setting(&mut config, section, name, value);
    if let Some(paths) = args.value("path") {
        put("Run", "Path", paths.clone());
    }
    if let Some(paths) = args.value("exclude-path") {
        put("Run", "ExcludePath", paths.clone());
    }
    if let Some(names) = args.value("full-name") {
        put("Filter", "FullName", names.clone());
    }
    if let Some(output) = args.value("output") {
        put("Output", "Verbosity", output.clone());
    }
    if args.has("passthru") {
        put("Run", "PassThru", Value::Bool(true));
    }
    let not_followed = not_followed(&config);
    let settings = settings(&config);
    let files = test_files(shell, &settings)?;
    let loaded: Vec<(PathBuf, Loaded)> = files.into_iter().map(|path| (path.clone(), crate::shell::load_script_whole(&path))).collect();
    // (What the runner can't do, PowerShell's own Pester does, when it's installed: a setting the runner hasn't takes
    // the whole run there, since it can be one for the whole run, as CodeCoverage or Tag are; a test file the
    // translator refuses goes there alone, the others running here, and its results are read back into this run.
    // Without PowerShell, such a file fails as a file whose discovery failed, saying why, and the others run)
    let refused = loaded.iter().any(|(_, l)| l.is_err());
    let pwsh = if !not_followed.is_empty() || refused { shell.pwsh() } else { None };
    // (Said, as for any script PowerShell runs in place of this)
    for (path, problem) in loaded.iter().filter_map(|(path, l)| l.as_ref().err().map(|e| (path, e))) {
        let problem = problem.split_once(" without PowerShell: ").map_or(problem.as_str(), |(_, what)| what).to_string();
        shell.said_untranslated(&crate::value::path_text(path), &[problem]);
    }
    if !not_followed.is_empty() {
        if let Some(pwsh) = pwsh {
            let why: Vec<String> = not_followed.iter().map(|n| format!("Pester's {n} isn't followed by Proxy Terminal's runner")).collect();
            shell.said_untranslated("the Pester run", &why);
            return with_powershell(shell, &pwsh, &config, &settings, out);
        }
        let why: Vec<String> = not_followed.iter().map(|n| format!("Pester's {n} isn't followed by Proxy Terminal's runner")).collect();
        return Err(Flow::Error(format!("Invoke-Pester: {}, and PowerShell isn't installed to run Pester itself", why.join("; "))));
    }
    let powershell = pwsh.as_deref().map(|pwsh| PowerShell { pwsh, config: &config });
    let summary = run(shell, &settings, loaded, powershell)?;
    finish(shell, &settings, summary, out)
}

/// Sets a configuration's setting (its section's, by name in any case).
fn put_setting(config: &mut Map, section: &str, name: &str, value: Value) {
    if let Some(held) = config.0.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(section)).map(|(_, v)| v)
        && let Value::Map(settings) = held
    {
        // (A copy of the section changed, so the configuration a script passed in stays as it was)
        let mut settings = settings.borrow().clone();
        let key = settings.keys().find(|k| k.eq_ignore_ascii_case(name)).cloned().unwrap_or_else(|| name.to_string());
        settings.insert(key, value);
        *held = Value::map(settings);
    }
}

/// PowerShell's Pester, for the test files the translator refuses, with the run's configuration.
#[derive(Clone, Copy)]
struct PowerShell<'a> {
    pwsh: &'a str,
    config: &'a Map,
}

/// A test file read and translated, or why it couldn't be.
type Loaded = Result<crate::shell::Script, String>;

/// Runs the test file a Pester command was called in outside Invoke-Pester (run as a script of its own), as Pester
/// does: the file's tests run, and the rest of the script doesn't.
pub(super) fn run_alone(shell: &mut Shell, _out: &mut Out) -> Res<()> {
    let Some(path) = shell.place().0 else {
        return Err(Flow::Error("Pester's Describe, It and set-ups run in a test file, with Invoke-Pester".into()));
    };
    let script = crate::shell::load_script_whole(&path).map_err(Flow::Error)?;
    let settings = Settings {
        paths: vec![crate::value::path_text(&path)],
        exclude: Vec::new(),
        full_names: Vec::new(),
        lines: Vec::new(),
        verbosity: Verbosity::Normal,
        pass_thru: false,
        skip_run: false,
        exit: false,
        throw: false,
    };
    let summary = run(shell, &settings, vec![(path, Ok(script))], None)?;
    finish(shell, &settings, summary, &mut Out::Discard)?;
    Err(Flow::Exit(0))
}

/// A wildcard path's text as written: each `` ` `` taken off the character it escapes.
fn unescape_wildcard(path: &str) -> String {
    let mut text = String::with_capacity(path.len());
    let mut chars = path.chars();
    while let Some(c) = chars.next() {
        match c {
            '`' => text.extend(chars.next()),
            other => text.push(other),
        }
    }
    text
}

/// The test files the paths name: a file as named, a folder's `*.Tests.ps1` files (its own first, by name, then its
/// folders'), leaving out those ExcludePath names.
fn test_files(shell: &mut Shell, settings: &Settings) -> Res<Vec<PathBuf>> {
    let mut files = Vec::new();
    for path in &settings.paths {
        // (A path is a wildcard path, as Pester reads it: `` ` `` keeps the character after it as written, so a
        // folder named with [ ] is given escaped, 2026-12-10)
        let whole = shell.path(&unescape_wildcard(path));
        if whole.is_file() {
            files.push(whole);
        } else if whole.is_dir() {
            folder_files(&whole, &mut files);
        } else if crate::glob::is_pattern(path) {
            let dir = whole.parent().map(Path::to_path_buf).unwrap_or_default();
            let pattern = whole.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let mut found: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
            found.sort();
            for item in found {
                let name = item.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if crate::glob::matches(&pattern, &name, true) {
                    if item.is_dir() { folder_files(&item, &mut files) } else { files.push(item) }
                }
            }
        } else {
            return Err(Flow::Error(format!("Invoke-Pester: Cannot find path '{}' because it does not exist.", crate::value::path_text(&whole))));
        }
    }
    let excluded: Vec<String> = settings.exclude.iter().map(|e| crate::value::path_text(&shell.path(e))).collect();
    files.retain(|f| {
        let text = crate::value::path_text(f);
        !excluded.iter().any(|e| crate::glob::matches(e, &text, true) || text.starts_with(&format!("{e}{}", std::path::MAIN_SEPARATOR)))
    });
    files.dedup();
    Ok(files)
}

fn folder_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort();
    for entry in &entries {
        let name = entry.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if entry.is_file() && name.ends_with(".tests.ps1") {
            files.push(entry.clone());
        }
    }
    for entry in &entries {
        if entry.is_dir() {
            folder_files(entry, files);
        }
    }
}

/// A test's result, as the run's results give it.
#[derive(Clone, Debug)]
pub(super) struct TestResult {
    /// Its name as written, and with `<name>` filled in once it ran (as Pester fills it in)
    pub template: String,
    pub name: String,
    /// Its blocks' names and its own as written, and as run
    pub path: Vec<String>,
    pub expanded_path: String,
    pub outcome: Outcome,
    pub file: String,
    pub line: usize,
    pub ms: f64,
    pub errors: Vec<Failure>,
    pub data: Option<Value>,
}

#[derive(Clone, Debug)]
pub(super) struct ContainerResult {
    pub file: String,
    pub result: &'static str,
    pub errors: Vec<Failure>,
    pub ms: f64,
    pub counts: [usize; 4],
}

/// What a run found and did.
#[derive(Clone, Debug, Default)]
pub(super) struct Summary {
    pub tests: Vec<TestResult>,
    pub containers: Vec<ContainerResult>,
    pub failed_blocks: Vec<String>,
    pub ms: f64,
}

impl Summary {
    fn count(&self, outcome: Outcome) -> usize {
        self.tests.iter().filter(|t| t.outcome == outcome).count()
    }

    fn failed_containers(&self) -> usize {
        self.containers.iter().filter(|c| !c.errors.is_empty()).count()
    }

    fn passed(&self) -> bool {
        self.count(Outcome::Failed) == 0 && self.failed_blocks.is_empty() && self.failed_containers() == 0
    }
}

/// Writes text where Pester writes (the screen, not the output), in Pester's colors where the shell has colors.
struct Screen {
    verbosity: Verbosity,
    color: bool,
}

/// Pester's colors, as the terminal's codes.
const MAGENTA: &str = "95";
const GREEN: &str = "92";
const CYAN: &str = "96";
const DARK_GREEN: &str = "32";
const GRAY: &str = "90";
const RED: &str = "91";
const YELLOW: &str = "93";
const WHITE: &str = "97";
const LIGHT_GRAY: &str = "37";

impl Screen {
    fn paint(&self, text: &str, color: &str) -> String {
        if self.color && !text.is_empty() { format!("\x1b[{color}m{text}\x1b[0m") } else { text.to_string() }
    }

    /// Writes parts of one line, each in its color, when the run writes at least `least`.
    fn line(&self, shell: &Shell, least: Verbosity, parts: &[(&str, &str)]) {
        if !self.shows(least) {
            return;
        }
        let text: String = parts.iter().map(|(t, c)| self.paint(t, c)).collect();
        shell.write_out(&format!("{text}\n"));
    }

    fn shows(&self, least: Verbosity) -> bool {
        match least {
            Verbosity::None => true,
            Verbosity::Normal => self.verbosity != Verbosity::None,
            Verbosity::Detailed => self.verbosity == Verbosity::Detailed,
        }
    }

    /// An error's lines, each after the margin.
    fn failures(&self, shell: &Shell, least: Verbosity, margin: &str, errors: &[Failure]) {
        let many = errors.len() > 1;
        for (i, error) in errors.iter().enumerate() {
            for (j, line) in error.lines().iter().enumerate() {
                let line = if many && j == 0 { format!("[{i}] {line}") } else { line.clone() };
                self.line(shell, least, &[(&format!("{margin}{line}"), RED)]);
            }
        }
    }
}

/// A length of time as Pester writes it: whole milliseconds under a second, else seconds to two places.
fn human(ms: f64) -> String {
    if ms < 1000.0 { format!("{}ms", ms.round() as i64) } else { format!("{}s", ((ms / 10.0).round() / 100.0)) }
}

/// Discovers the files' tests, runs the ones the filters choose, and says how they went.
fn run(shell: &mut Shell, settings: &Settings, files: Vec<(PathBuf, Loaded)>, powershell: Option<PowerShell>) -> Res<Summary> {
    let started = Instant::now();
    let screen = Screen { verbosity: settings.verbosity, color: shell.colored() };
    // (A run inside a test's run is a run of its own: the outer one is put back after)
    let outer = shell.pester.take();
    shell.pester = Some(Box::default());
    let result = run_files(shell, settings, &screen, files, powershell);
    let runner = shell.pester.take();
    shell.pester = outer;
    result?;
    let runner = runner.expect("the run");
    let summary = summarize(&runner, started.elapsed().as_secs_f64() * 1000.0);
    report(shell, &screen, &summary);
    Ok(summary)
}

fn run_files(shell: &mut Shell, settings: &Settings, screen: &Screen, files: Vec<(PathBuf, Loaded)>, powershell: Option<PowerShell>) -> Res<()> {
    screen.line(shell, Verbosity::Detailed, &[("Pester run by Proxy Terminal", MAGENTA)]);
    let count = files.len();
    if settings.skip_run {
        screen.line(shell, Verbosity::Normal, &[(&format!("\nStarting discovery in {count} files."), MAGENTA)]);
    } else {
        screen.line(shell, Verbosity::Normal, &[(&format!("\nRunning tests from {count} files."), MAGENTA)]);
    }
    let discovery = Instant::now();
    let refused: Vec<PathBuf> = files.iter().filter(|(_, l)| l.is_err()).map(|(p, _)| p.clone()).collect();
    let foreign = match powershell {
        Some(powershell) if !refused.is_empty() => Some(with_powershell_files(shell, powershell, &refused)?),
        _ => None,
    };
    for (path, loaded) in files {
        let lines = loaded.as_ref().ok().and_then(|script| script.lines.clone());
        let powershell = loaded.as_ref().map_or_else(|_| crate::shell::is_powershell(&path), |script| script.powershell);
        let text = std::fs::read_to_string(&path).unwrap_or_default().lines().map(str::to_string).collect();
        let file = with_runner(shell, |r| {
            r.blocks.push(BlockNode {
                name: String::new(),
                template: String::new(),
                command: "",
                parent: None,
                file: r.files.len(),
                items: Vec::new(),
                before_all: Vec::new(),
                after_all: Vec::new(),
                before_each: Vec::new(),
                after_each: Vec::new(),
                data: None,
                skip: false,
                line: 0,
                errors: Vec::new(),
                shown: false,
                ms: 0.0,
            });
            let root = r.blocks.len() - 1;
            r.files.push(FileNode { path: path.clone(), lines: lines.clone(), powershell, text, root, failed: None, ms: 0.0, foreign: false });
            r.files.len() - 1
        })
        .expect("the run");
        match &loaded {
            Ok(script) => discover(shell, file, &script.block)?,
            Err(message) => match foreign.as_ref().and_then(|found| found.iter().find(|c| same_file(&field(c, "file").to_text(), &path))) {
                Some(container) => {
                    with_runner(shell, |r| adopt(r, file, container));
                }
                None => {
                    let message = if foreign.is_some() { format!("{message}; PowerShell's Pester didn't finish its run of it") } else { message.clone() };
                    let failure = Failure { message, exception: None, file: crate::value::path_text(&path), line: 0, written: None, shown: None };
                    with_runner(shell, |r| r.files[file].failed = Some(failure));
                }
            },
        }
        let failed = with_runner(shell, |r| r.files[file].failed.clone()).flatten();
        if let Some(failure) = failed {
            screen.line(shell, Verbosity::Normal, &[(&format!("[-] Discovery in {} failed with:", crate::value::path_text(&path)), RED)]);
            screen.failures(shell, Verbosity::Normal, "", &[failure]);
        }
    }
    let found = with_runner(shell, |r| r.tests.len()).unwrap_or(0);
    if settings.skip_run {
        let took = human(discovery.elapsed().as_secs_f64() * 1000.0);
        screen.line(shell, Verbosity::Normal, &[(&format!("Discovery found {found} tests in {took}."), MAGENTA)]);
    }
    let selecting = !settings.full_names.is_empty() || !settings.lines.is_empty();
    with_runner(shell, |r| select(r, settings));
    if selecting {
        if !settings.full_names.is_empty() {
            screen.line(shell, Verbosity::Detailed, &[(&format!("Filter 'FullName' set to ('{}').", settings.full_names.join("', '")), MAGENTA)]);
        }
        if !settings.lines.is_empty() {
            screen.line(shell, Verbosity::Detailed, &[(&format!("Filter 'Line' set to ('{}').", settings.lines.join("', '")), MAGENTA)]);
        }
        let chosen = with_runner(shell, |r| r.tests.iter().filter(|t| t.selected).count()).unwrap_or(0);
        screen.line(shell, Verbosity::Detailed, &[(&format!("Filters selected {chosen} tests to run."), MAGENTA)]);
    }
    if settings.skip_run {
        screen.line(shell, Verbosity::Normal, &[("\nTest run was skipped.", MAGENTA)]);
        return Ok(());
    }
    for file in 0..count {
        let (path, lines, powershell, root, failed, foreign) = with_runner(shell, |r| {
            let f = &r.files[file];
            (f.path.clone(), f.lines.clone(), f.powershell, f.root, f.failed.is_some(), f.foreign)
        })
        .expect("the run");
        let mut tests = Vec::new();
        with_runner(shell, |r| r.tests_in(root, &mut tests));
        let any = with_runner(shell, |r| tests.iter().any(|&t| r.tests[t].selected)).unwrap_or(false);
        if failed || !any {
            continue;
        }
        screen.line(shell, Verbosity::Detailed, &[(&format!("\nRunning tests from '{}'", crate::value::path_text(&path)), MAGENTA)]);
        if foreign {
            replay_block(shell, screen, root);
            container_end(shell, screen, file);
            continue;
        }
        let started = Instant::now();
        let functions = shell.kept_functions();
        let was = shell.enter_file(&path, lines, powershell);
        let result = run_block(shell, screen, root);
        shell.leave_file(was);
        shell.put_back_functions(functions);
        result?;
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        with_runner(shell, |r| r.files[file].ms = ms);
        container_end(shell, screen, file);
    }
    Ok(())
}

/// Runs a file to find its tests: its code, and its blocks' bodies, with BeforeDiscovery's. Functions and variables
/// it makes are gone after, as discovery's are in Pester.
fn discover(shell: &mut Shell, file: usize, block: &crate::ast::Block) -> Res<()> {
    let (path, lines, powershell, root) = with_runner(shell, |r| {
        r.discovering = true;
        let f = &r.files[file];
        r.stack = vec![f.root];
        (f.path.clone(), f.lines.clone(), f.powershell, f.root)
    })
    .expect("the run");
    let started = Instant::now();
    let functions = shell.kept_functions();
    let was = shell.enter_file(&path, lines, powershell);
    let result = shell.run_block(block, &mut Out::Discard);
    let result = match result {
        Ok(()) | Err(Flow::Return(_)) => Ok(None),
        Err(flow) => failure_of(shell, flow).map(Some),
    };
    shell.leave_file(was);
    shell.put_back_functions(functions);
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    with_runner(shell, |r| {
        r.discovering = false;
        r.stack.clear();
        r.files[file].ms = ms;
        let _ = root;
    });
    match result {
        Ok(Some(failure)) => {
            // (A file whose discovery failed has no tests: those it found before are left out, as Pester's are)
            with_runner(shell, |r| {
                r.files[file].failed = Some(failure);
                let mut tests = Vec::new();
                r.tests_in(root, &mut tests);
                for t in tests {
                    r.tests[t].selected = false;
                }
                r.blocks[root].items.clear();
            });
            Ok(())
        }
        Ok(None) => Ok(()),
        Err(flow) => Err(flow),
    }
}

/// Chooses the tests the filters name: by full name (wildcards, any case), or by a file's line (a test's, or a
/// block's for every test in it); every test when there are none.
fn select(runner: &mut Runner, settings: &Settings) {
    if settings.full_names.is_empty() && settings.lines.is_empty() {
        return;
    }
    for t in 0..runner.tests.len() {
        // (PowerShell's Pester chose a refused file's tests by the same filters)
        if !runner.tests[t].selected || runner.files[runner.blocks[runner.tests[t].block].file].foreign {
            continue;
        }
        let test = &runner.tests[t];
        // (By the names as written, `<name>` left in, as Pester's filters take them)
        let full = runner.template_of(test.block, Some(&test.template)).join(".");
        let by_name = settings.full_names.iter().any(|f| crate::glob::matches(f, &full, true));
        let file = crate::value::path_text(&runner.files[runner.blocks[test.block].file].path);
        let mut lines = vec![test.line];
        let mut at = Some(test.block);
        while let Some(b) = at {
            lines.push(runner.blocks[b].line);
            at = runner.blocks[b].parent;
        }
        let by_line = settings.lines.iter().any(|l| {
            let Some((path, line)) = l.rsplit_once(':') else { return false };
            let same_file = crate::value::path_text(Path::new(path)) == file || Path::new(&file).ends_with(path);
            same_file && line.trim().parse::<usize>().is_ok_and(|n| n > 0 && lines.contains(&n))
        });
        runner.tests[t].selected = by_name || by_line;
    }
}

/// The blocks from a file's root to this one.
fn chain(runner: &Runner, block: usize) -> Vec<usize> {
    let mut blocks = vec![block];
    let mut at = runner.blocks[block].parent;
    while let Some(b) = at {
        blocks.push(b);
        at = runner.blocks[b].parent;
    }
    blocks.reverse();
    blocks
}

/// Writes a block's name (and those of blocks around it not yet written) before its first test, as Pester does.
fn show_block(shell: &mut Shell, screen: &Screen, block: usize) {
    let Some((todo, firsts)) = with_runner(shell, |r| {
        let todo: Vec<usize> = chain(r, block).into_iter().filter(|&b| !r.blocks[b].command.is_empty() && !r.blocks[b].shown).collect();
        let firsts: Vec<bool> = todo
            .iter()
            .map(|&b| {
                let parent = r.blocks[b].parent.expect("a block's parent");
                r.blocks[parent].items.iter().find_map(|i| if let Item::Block(f) = i { Some(*f) } else { None }) == Some(b)
            })
            .collect();
        for &b in &todo {
            r.blocks[b].shown = true;
        }
        (todo, firsts)
    }) else {
        return;
    };
    for (b, first) in todo.into_iter().zip(firsts) {
        let (level, command, name) = with_runner(shell, |r| (chain(r, b).len() - 2, r.blocks[b].command, r.blocks[b].name.clone())).expect("the run");
        if level == 0 && !first {
            screen.line(shell, Verbosity::Detailed, &[("", WHITE)]);
        }
        let (text, color) = if command == "Describe" { (format!("Describing {name}"), GREEN) } else { (format!("Context {name}"), CYAN) };
        screen.line(shell, Verbosity::Detailed, &[(&format!("{}{text}", " ".repeat(level)), color)]);
    }
}

/// Runs a hook or a test's body, with the output dropped (Pester's tests' output goes nowhere), giving its failure.
fn attempt(shell: &mut Shell, block: &crate::ast::Block) -> Res<Option<Failure>> {
    with_runner(shell, |r| r.failure = None);
    match shell.as_try(|shell| shell.run_block(block, &mut Out::Discard)) {
        Ok(()) | Err(Flow::Return(_)) => Ok(None),
        Err(flow) => failure_of(shell, flow).map(Some),
    }
}

/// A Pester TestDrive: a new temporary folder, as `$TestDrive`, for a block's tests.
fn test_drive(shell: &mut Shell) -> Option<String> {
    let mut out = Out::Capture(Vec::new());
    shell.run_named("tempdir", vec![Value::Str("--new".into()), Value::Str("Pester_".into())], vec![true, false], None, &mut out).ok()?;
    let Out::Capture(found) = out else { return None };
    found.first().map(Value::to_text)
}

fn run_block(shell: &mut Shell, screen: &Screen, block: usize) -> Res<()> {
    let (selected, skipped, data, command) = with_runner(shell, |r| {
        let mut tests = Vec::new();
        r.tests_in(block, &mut tests);
        let chosen: Vec<usize> = tests.into_iter().filter(|&t| r.tests[t].selected).collect();
        let skipped = chosen.iter().all(|&t| r.tests[t].skip);
        (chosen, skipped, r.blocks[block].data.clone(), r.blocks[block].command)
    })
    .expect("the run");
    if selected.is_empty() {
        return Ok(());
    }
    let started = Instant::now();
    let functions = shell.kept_functions();
    shell.push_scope();
    with_runner(shell, |r| r.stack.push(block));
    set_data(shell, data.as_ref());
    let drive = if command.is_empty() { None } else { test_drive(shell) };
    if let Some(drive) = &drive {
        shell.set_var("testdrive", Value::Str(drive.clone()));
    }
    let result = run_inside(shell, screen, block, skipped);
    with_runner(shell, |r| {
        mock::end_mocks(r, mock::Owner::Block(block));
        r.stack.pop();
        r.blocks[block].ms = started.elapsed().as_secs_f64() * 1000.0;
    });
    if let Some(drive) = drive {
        let _ = std::fs::remove_dir_all(drive);
    }
    shell.pop_scope();
    shell.put_back_functions(functions);
    result?;
    block_end(shell, screen, block);
    Ok(())
}

/// A block's BeforeAll, its tests and blocks, and its AfterAll (none of them when every test in it is skipped). When
/// BeforeAll fails, its tests fail without running; AfterAll still runs, as Pester's does, so what BeforeAll made
/// before it failed is cleaned up (2026-12-10: it was skipped).
fn run_inside(shell: &mut Shell, screen: &Screen, block: usize, skipped: bool) -> Res<()> {
    let (before, after, items) = with_runner(shell, |r| {
        let b = &r.blocks[block];
        (b.before_all.clone(), b.after_all.clone(), b.items.clone())
    })
    .expect("the run");
    let mut set_up = true;
    if !skipped {
        for hook in &before {
            if let Some(failure) = attempt(shell, hook)? {
                with_runner(shell, |r| {
                    r.blocks[block].errors.push(failure);
                    let mut tests = Vec::new();
                    r.tests_in(block, &mut tests);
                    for t in tests {
                        if r.tests[t].selected && !r.tests[t].skip {
                            r.tests[t].outcome = Outcome::Failed;
                        }
                    }
                });
                set_up = false;
                break;
            }
        }
    }
    if set_up {
        for item in items {
            match item {
                Item::Test(t) => run_test(shell, screen, t)?,
                Item::Block(b) => run_block(shell, screen, b)?,
            }
        }
    }
    if !skipped {
        for hook in &after {
            if let Some(failure) = attempt(shell, hook)? {
                with_runner(shell, |r| r.blocks[block].errors.push(failure));
            }
        }
    }
    Ok(())
}

/// A block's failure (its BeforeAll's or AfterAll's), written with the tests it left unrun.
fn block_end(shell: &mut Shell, screen: &Screen, block: usize) {
    let Some((errors, command, path, level, unrun, has_tests)) = with_runner(shell, |r| {
        let b = &r.blocks[block];
        let path = r.path_of(block, None);
        let mut tests = Vec::new();
        r.tests_in(block, &mut tests);
        let unrun: Vec<String> = tests
            .iter()
            .filter(|&&t| r.tests[t].selected && !r.tests[t].skip && r.tests[t].outcome == Outcome::Failed && r.tests[t].errors.is_empty())
            .map(|&t| r.path_of(r.tests[t].block, Some(&r.tests[t].name)).join("."))
            .collect();
        (b.errors.clone(), b.command, path.join("."), path.len(), unrun, !tests.is_empty())
    }) else {
        return;
    };
    if errors.is_empty() || command.is_empty() {
        return;
    }
    if has_tests {
        show_block(shell, screen, block);
    }
    let margin = if screen.verbosity == Verbosity::Detailed { " ".repeat(level + 1) } else { " ".to_string() };
    screen.line(shell, Verbosity::Normal, &[(&format!("[-] {command} {path} failed"), RED)]);
    screen.failures(shell, Verbosity::Normal, &margin, &errors);
    for test in unrun {
        screen.line(shell, Verbosity::Detailed, &[(&format!("{margin}[-] {test}"), RED)]);
    }
}

/// A file's own failure (its BeforeAll's or AfterAll's, outside any block), and in Normal output a file that passed.
fn container_end(shell: &mut Shell, screen: &Screen, file: usize) {
    let Some((path, errors, unrun, passed, total, ms)) = with_runner(shell, |r| {
        let f = &r.files[file];
        let mut tests = Vec::new();
        r.tests_in(f.root, &mut tests);
        let unrun: Vec<String> = tests
            .iter()
            .filter(|&&t| r.tests[t].selected && !r.tests[t].skip && r.tests[t].outcome == Outcome::Failed && r.tests[t].errors.is_empty())
            .map(|&t| r.path_of(r.tests[t].block, Some(&r.tests[t].name)).join("."))
            .collect();
        let errors = r.blocks[f.root].errors.clone();
        let failed = tests.iter().any(|&t| r.tests[t].outcome == Outcome::Failed) || r.blocks.iter().any(|b| b.file == file && !b.errors.is_empty());
        (crate::value::path_text(&f.path), errors, unrun, !failed, tests.len(), f.ms)
    }) else {
        return;
    };
    if !errors.is_empty() {
        screen.line(shell, Verbosity::Normal, &[(&format!("[-] {path} failed with:"), RED)]);
        screen.failures(shell, Verbosity::Normal, "", &errors);
        for test in unrun {
            screen.line(shell, Verbosity::Detailed, &[(&format!(" [-] {test}"), RED)]);
        }
    }
    if screen.verbosity == Verbosity::Normal && passed {
        let count = if total == 1 { "1 test".to_string() } else { format!("{total} tests") };
        screen.line(shell, Verbosity::Normal, &[(&format!("[+] {path}"), DARK_GREEN), (&format!(" {}", human(ms)), GRAY), (&format!(" ({count})"), GRAY)]);
    }
}

/// Runs a test: its blocks' BeforeEach (outermost first), its body, and their AfterEach (innermost first), in a scope
/// of its own with its -ForEach item's keys as variables.
fn run_test(shell: &mut Shell, screen: &Screen, test: usize) -> Res<()> {
    let Some((selected, skip, block, data, body)) = with_runner(shell, |r| {
        let t = &r.tests[test];
        (t.selected, t.skip, t.block, t.data.clone(), t.body.clone())
    }) else {
        return Ok(());
    };
    if !selected {
        return Ok(());
    }
    show_block(shell, screen, block);
    if skip {
        with_runner(shell, |r| r.tests[test].outcome = Outcome::Skipped);
        test_end(shell, screen, test);
        return Ok(());
    }
    let started = Instant::now();
    let blocks = with_runner(shell, |r| {
        r.test = Some(test);
        chain(r, block)
    })
    .expect("the run");
    let functions = shell.kept_functions();
    shell.push_scope();
    set_data(shell, data.as_ref());
    let result = (|| -> Res<Vec<Failure>> {
        let mut errors = Vec::new();
        'before: for &b in &blocks {
            let hooks = with_runner(shell, |r| r.blocks[b].before_each.clone()).unwrap_or_default();
            for hook in &hooks {
                if let Some(failure) = attempt(shell, hook)? {
                    errors.push(failure);
                    break 'before;
                }
            }
        }
        if errors.is_empty()
            && let Some(failure) = attempt(shell, &body)?
        {
            errors.push(failure);
        }
        for &b in blocks.iter().rev() {
            let hooks = with_runner(shell, |r| r.blocks[b].after_each.clone()).unwrap_or_default();
            for hook in &hooks {
                if let Some(failure) = attempt(shell, hook)? {
                    errors.push(failure);
                }
            }
        }
        Ok(errors)
    })();
    shell.pop_scope();
    shell.put_back_functions(functions);
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    with_runner(shell, |r| {
        mock::end_mocks(r, mock::Owner::Test(test));
        r.test = None;
    });
    let errors = result?;
    with_runner(shell, |r| {
        let t = &mut r.tests[test];
        t.outcome = if errors.is_empty() { Outcome::Passed } else { Outcome::Failed };
        t.errors = errors;
        t.ms = ms;
    });
    test_end(shell, screen, test);
    Ok(())
}

/// A test's line: `[+] name 5ms` (Detailed), or `[-]` with why it failed, or `[!]` for one skipped.
fn test_end(shell: &mut Shell, screen: &Screen, test: usize) {
    let Some((name, full, level, outcome, ms, errors)) = with_runner(shell, |r| {
        let t = &r.tests[test];
        let path = r.path_of(t.block, Some(&t.name));
        (t.name.clone(), path.join("."), path.len(), t.outcome, t.ms, t.errors.clone())
    }) else {
        return;
    };
    let time = format!(" {}", human(ms));
    let detailed = screen.verbosity == Verbosity::Detailed;
    let margin = if detailed { " ".repeat(level) } else { String::new() };
    let error_margin = format!("{margin} ");
    match outcome {
        Outcome::Passed => screen.line(shell, Verbosity::Detailed, &[(&format!("{margin}[+] {name}"), DARK_GREEN), (&time, GRAY)]),
        Outcome::Skipped => screen.line(shell, Verbosity::Detailed, &[(&format!("{margin}[!] {name}"), YELLOW), (&time, GRAY)]),
        Outcome::Failed => {
            let shown = if detailed { name } else { full };
            screen.line(shell, Verbosity::Normal, &[(&format!("{margin}[-] {shown}"), RED), (&time, GRAY)]);
            screen.failures(shell, Verbosity::Normal, &error_margin, &errors);
        }
        Outcome::NotRun => {}
    }
}

/// What the run found and did, for its summary and results.
fn summarize(runner: &Runner, ms: f64) -> Summary {
    let mut summary = Summary { ms, ..Summary::default() };
    for (i, file) in runner.files.iter().enumerate() {
        let mut tests = Vec::new();
        listed(runner, file.root, &mut tests);
        let path = crate::value::path_text(&file.path);
        let mut counts = [0; 4];
        for &t in &tests {
            let test = &runner.tests[t];
            counts[match test.outcome {
                Outcome::Passed => 0,
                Outcome::Failed => 1,
                Outcome::Skipped => 2,
                Outcome::NotRun => 3,
            }] += 1;
            let ran = test.outcome != Outcome::NotRun;
            let names = runner.template_of(test.block, Some(&test.template));
            summary.tests.push(TestResult {
                template: test.template.clone(),
                name: if ran { test.name.clone() } else { test.template.clone() },
                expanded_path: if ran { runner.path_of(test.block, Some(&test.name)).join(".") } else { names.join(".") },
                path: names,
                outcome: test.outcome,
                file: path.clone(),
                line: test.line,
                ms: test.ms,
                errors: test.errors.clone(),
                data: test.data.clone(),
            });
        }
        let mut errors: Vec<Failure> = file.failed.iter().cloned().collect();
        errors.extend(runner.blocks[file.root].errors.iter().cloned());
        let blocks_failed = runner.blocks.iter().any(|b| b.file == i && !b.errors.is_empty());
        let result = if !errors.is_empty() || counts[1] > 0 || blocks_failed {
            "Failed"
        } else if counts[0] + counts[2] > 0 {
            "Passed"
        } else {
            "NotRun"
        };
        summary.containers.push(ContainerResult { file: path, result, errors, ms: file.ms, counts });
    }
    for (b, block) in runner.blocks.iter().enumerate() {
        if !block.command.is_empty() && !block.errors.is_empty() {
            summary.failed_blocks.push(runner.path_of(b, None).join("."));
        }
    }
    summary
}

/// The tests of a block as Pester's results list them: its own first, then its blocks'.
fn listed(runner: &Runner, block: usize, found: &mut Vec<usize>) {
    let items = &runner.blocks[block].items;
    found.extend(items.iter().filter_map(|i| if let Item::Test(t) = i { Some(*t) } else { None }));
    for item in items {
        if let Item::Block(b) = item {
            listed(runner, *b, found);
        }
    }
}

/// The summary Pester ends a run with.
fn report(shell: &mut Shell, screen: &Screen, summary: &Summary) {
    let (passed, failed, skipped, not_run) =
        (summary.count(Outcome::Passed), summary.count(Outcome::Failed), summary.count(Outcome::Skipped), summary.count(Outcome::NotRun));
    screen.line(shell, Verbosity::Normal, &[(&format!("Tests completed in {}", human(summary.ms)), WHITE)]);
    let (success, failure) = if failed > 0 { (WHITE, RED) } else { (DARK_GREEN, GRAY) };
    screen.line(
        shell,
        Verbosity::Normal,
        &[
            (&format!("Tests Passed: {passed}, "), success),
            (&format!("Failed: {failed}, "), failure),
            (&format!("Skipped: {skipped}, "), if skipped > 0 { YELLOW } else { GRAY }),
            ("Inconclusive: 0, ", GRAY),
            (&format!("NotRun: {not_run}"), if not_run > 0 { LIGHT_GRAY } else { GRAY }),
        ],
    );
    if !summary.failed_blocks.is_empty() {
        screen.line(shell, Verbosity::Normal, &[(&format!("BeforeAll \\ AfterAll failed: {}", summary.failed_blocks.len()), RED)]);
        let names: Vec<String> = summary.failed_blocks.iter().map(|b| format!("  - {b}")).collect();
        screen.line(shell, Verbosity::Normal, &[(&names.join("\n"), RED)]);
    }
    let containers: Vec<String> = summary.containers.iter().filter(|c| !c.errors.is_empty()).map(|c| format!("  - {}", c.file)).collect();
    if !containers.is_empty() {
        screen.line(shell, Verbosity::Normal, &[(&format!("Container failed: {}", containers.len()), RED)]);
        screen.line(shell, Verbosity::Normal, &[(&containers.join("\n"), RED)]);
    }
}

/// The run's end: its results passed back (-PassThru), its failures thrown (Run.Throw) or exited with (Run.Exit), and
/// `$LASTEXITCODE` the number that failed, as Pester sets it.
fn finish(shell: &mut Shell, settings: &Settings, summary: Summary, out: &mut Out) -> Res<()> {
    let failed = summary.count(Outcome::Failed) + summary.failed_blocks.len() + summary.failed_containers();
    shell.set_global("exitcode", Value::Int(failed as i64));
    if settings.throw && failed > 0 {
        let mut parts = Vec::new();
        let plural = |n: usize, what: &str| format!("{n} {what}{} failed", if n > 1 { "s" } else { "" });
        if summary.count(Outcome::Failed) > 0 {
            parts.push(plural(summary.count(Outcome::Failed), "test"));
        }
        if !summary.failed_blocks.is_empty() {
            parts.push(plural(summary.failed_blocks.len(), "block"));
        }
        if summary.failed_containers() > 0 {
            parts.push(plural(summary.failed_containers(), "container"));
        }
        return Err(Flow::Error(format!("Pester run failed, because {}", join_and(&parts))));
    }
    if settings.exit && failed > 0 {
        return Err(Flow::Exit(failed as i32));
    }
    if settings.pass_thru {
        shell.emit(out, results(&summary));
    }
    shell.status = 0;
    Ok(())
}

fn join_and(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn list(items: Vec<Value>) -> Value {
    Value::list(items)
}

/// The results as Pester passes them back: Result, the counts, Tests (each with its Name, Path, Result, Duration,
/// ErrorRecord ...), Containers and FailedBlocks.
fn results(summary: &Summary) -> Value {
    let test_value = |t: &TestResult| {
        let mut map = Map::new();
        map.insert("Name", Value::Str(t.template.clone()));
        map.insert("Path", list(t.path.iter().cloned().map(Value::Str).collect()));
        map.insert("Data", t.data.clone().unwrap_or_default());
        map.insert("ExpandedName", Value::Str(t.name.clone()));
        map.insert("ExpandedPath", Value::Str(t.expanded_path.clone()));
        map.insert("Result", Value::Str(t.outcome.name().into()));
        map.insert("ErrorRecord", list(t.errors.iter().map(Failure::record).collect()));
        map.insert("Duration", Value::Span(t.ms / 1000.0));
        let mut block = Map::new();
        block.insert("File", Value::Str(t.file.clone()));
        block.insert("ToString", Value::Str(String::new()));
        map.insert("ScriptBlock", Value::map(block));
        map.insert("StartLine", Value::Int(t.line as i64));
        map.insert("Executed", Value::Bool(matches!(t.outcome, Outcome::Passed | Outcome::Failed)));
        map.insert("Passed", Value::Bool(t.outcome == Outcome::Passed));
        map.insert("Skipped", Value::Bool(t.outcome == Outcome::Skipped));
        map.insert("ShouldRun", Value::Bool(t.outcome != Outcome::NotRun));
        Value::map(map)
    };
    let tests: Vec<Value> = summary.tests.iter().map(test_value).collect();
    let of = |outcome: Outcome| list(summary.tests.iter().filter(|t| t.outcome == outcome).map(test_value).collect());
    let containers: Vec<Value> = summary
        .containers
        .iter()
        .map(|c| {
            // (2026-12-10: a file that didn't run counts no tests, as Pester's containers don't, not its tests as NotRun)
            let counts = if c.result == "NotRun" { [0; 4] } else { c.counts };
            let mut map = Map::new();
            map.insert("Name", Value::Str(c.file.clone()));
            map.insert("Type", Value::Str("File".into()));
            map.insert("Item", Value::Str(c.file.clone()));
            map.insert("Result", Value::Str(c.result.into()));
            map.insert("ErrorRecord", list(c.errors.iter().map(Failure::record).collect()));
            map.insert("PassedCount", Value::Int(counts[0] as i64));
            map.insert("FailedCount", Value::Int(counts[1] as i64));
            map.insert("SkippedCount", Value::Int(counts[2] as i64));
            map.insert("NotRunCount", Value::Int(counts[3] as i64));
            map.insert("TotalCount", Value::Int(counts.iter().sum::<usize>() as i64));
            map.insert("Duration", Value::Span(c.ms / 1000.0));
            map.insert("Passed", Value::Bool(c.result != "Failed"));
            Value::map(map)
        })
        .collect();
    let count = |n: usize| Value::Int(n as i64);
    let mut map = Map::new();
    map.insert("Result", Value::Str(if summary.passed() { "Passed" } else { "Failed" }.into()));
    map.insert("FailedCount", count(summary.count(Outcome::Failed)));
    map.insert("FailedBlocksCount", count(summary.failed_blocks.len()));
    map.insert("FailedContainersCount", count(summary.failed_containers()));
    map.insert("PassedCount", count(summary.count(Outcome::Passed)));
    map.insert("SkippedCount", count(summary.count(Outcome::Skipped)));
    map.insert("InconclusiveCount", count(0));
    map.insert("NotRunCount", count(summary.count(Outcome::NotRun)));
    map.insert("TotalCount", count(summary.tests.len()));
    map.insert("Duration", Value::Span(summary.ms / 1000.0));
    map.insert("Executed", Value::Bool(true));
    map.insert("Containers", list(containers));
    map.insert("Tests", list(tests));
    map.insert("Passed", of(Outcome::Passed));
    map.insert("Failed", of(Outcome::Failed));
    map.insert("Skipped", of(Outcome::Skipped));
    map.insert("NotRun", of(Outcome::NotRun));
    map.insert("FailedBlocks", list(summary.failed_blocks.iter().cloned().map(Value::Str).collect()));
    map.insert("FailedContainers", list(summary.containers.iter().filter(|c| !c.errors.is_empty()).map(|c| Value::Str(c.file.clone())).collect()));
    Value::map(Map(map.0, MapKind::Object))
}

/// What PowerShell's Pester is asked to write back of its run, read into the runner's own results.
const PROJECTION: &str = "[ordered]@{ ms = [double]$r.Duration.TotalMilliseconds; failedBlocks = @($r.FailedBlocks | ForEach-Object { \"$($_.ExpandedPath)\" }); tests = @($r.Tests | ForEach-Object { [ordered]@{ template = $_.Name; name = $_.ExpandedName; path = @($_.Path); expanded = $_.ExpandedPath; result = \"$($_.Result)\"; file = \"$($_.ScriptBlock.File)\"; line = $_.StartLine; ms = [double]$_.Duration.TotalMilliseconds; errors = @($_.ErrorRecord | ForEach-Object { [ordered]@{ message = \"$_\"; trace = \"$($_.ScriptStackTrace)\" } }) } }); containers = @($r.Containers | ForEach-Object { [ordered]@{ file = \"$($_.Item)\"; result = \"$($_.Result)\"; ms = [double]$_.Duration.TotalMilliseconds; errors = @($_.ErrorRecord | ForEach-Object { [ordered]@{ message = \"$_\"; trace = \"$($_.ScriptStackTrace)\" } }) } }) }";

/// Runs the tests with PowerShell's own Pester, for what the runner can't run (a test file the translator refuses, or
/// a setting it hasn't): its configuration handed over as JSON, and its results read back.
fn with_powershell(shell: &mut Shell, pwsh: &str, config: &Map, settings: &Settings, out: &mut Out) -> Res<()> {
    let dir = handover_dir(shell)?;
    let (config_path, result_path) = (dir.join("config.json"), dir.join("result.json"));
    std::fs::write(&config_path, crate::json::write(&Value::map(config.clone()), false)).map_err(|e| Flow::Error(format!("Invoke-Pester: {e}")))?;
    let script = format!("{}\n{PROJECTION} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath {} -Encoding utf8", handover_start(&config_path), quote_path(&result_path));
    let args = vec![Value::Str("-NoProfile".into()), Value::Str("-NonInteractive".into()), Value::Str("-Command".into()), Value::Str(script)];
    shell.run_named(pwsh, args, vec![false; 4], None, &mut Out::Print)?;
    let text = std::fs::read_to_string(&result_path).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let Ok(read) = crate::json::read(text.trim_start_matches('\u{feff}')) else {
        return Err(Flow::Error("Invoke-Pester: PowerShell's Pester didn't finish its run".into()));
    };
    finish(shell, settings, read_summary(&read), out)
}

/// The runner's summary of what PowerShell's Pester wrote back.
fn read_summary(read: &Value) -> Summary {
    let failures = |v: &Value| failures_of(&field(v, "errors"));
    let tests: Vec<TestResult> = field(read, "tests")
        .into_items()
        .iter()
        .map(|t| TestResult {
            template: field(t, "template").to_text(),
            name: field(t, "name").to_text(),
            path: field(t, "path").into_items().iter().map(Value::to_text).collect(),
            expanded_path: field(t, "expanded").to_text(),
            outcome: outcome_of(&field(t, "result").to_text()),
            file: field(t, "file").to_text(),
            line: field(t, "line").as_int().unwrap_or(0) as usize,
            ms: number(field(t, "ms")),
            errors: failures(t),
            data: None,
        })
        .collect();
    let containers = field(read, "containers")
        .into_items()
        .iter()
        .map(|c| {
            let file = field(c, "file").to_text();
            let mut counts = [0; 4];
            for t in tests.iter().filter(|t| t.file == file) {
                counts[match t.outcome {
                    Outcome::Passed => 0,
                    Outcome::Failed => 1,
                    Outcome::Skipped => 2,
                    Outcome::NotRun => 3,
                }] += 1;
            }
            let result = match field(c, "result").to_text().as_str() {
                "Failed" => "Failed",
                "Passed" => "Passed",
                _ => "NotRun",
            };
            ContainerResult { file, result, errors: failures(c), ms: number(field(c, "ms")), counts }
        })
        .collect();
    Summary { tests, containers, failed_blocks: field(read, "failedBlocks").into_items().iter().map(Value::to_text).collect(), ms: number(field(read, "ms")) }
}

fn field(value: &Value, name: &str) -> Value {
    value.field(name).unwrap_or_default()
}

fn number(value: Value) -> f64 {
    value.as_number().map(|n| n.as_f64()).unwrap_or(0.0)
}

fn outcome_of(text: &str) -> Outcome {
    match text {
        "Passed" => Outcome::Passed,
        "Failed" => Outcome::Failed,
        "Skipped" => Outcome::Skipped,
        _ => Outcome::NotRun,
    }
}

/// The failures PowerShell's Pester wrote back: each one's message, where (from its stack trace), and the lines Pester
/// gives for it when it wrote them.
fn failures_of(errors: &Value) -> Vec<Failure> {
    errors
        .clone()
        .into_items()
        .iter()
        .map(|e| {
            let shown: Vec<String> = field(e, "lines").into_items().iter().map(Value::to_text).collect();
            // (Where it failed: the place Pester shows, else the first place in its stack trace outside Pester's
            // own module, whose Should failures start there)
            let shown_place = shown.iter().rev().filter(|l| l.starts_with("at ")).find_map(|l| {
                let (rest, line) = l.rsplit_once(':')?;
                let (_, file) = rest.rsplit_once(", ")?;
                Some((file.to_string(), line.trim().parse().ok()?))
            });
            let trace = field(e, "trace").to_text();
            let places: Vec<(String, usize)> = trace
                .lines()
                .filter_map(|l| {
                    let (_, place) = l.split_once(", ")?;
                    let (file, line) = place.rsplit_once(": line ")?;
                    Some((file.to_string(), line.trim().parse().ok()?))
                })
                .collect();
            let (file, line) = shown_place
                .or_else(|| places.iter().find(|(f, _)| !f.ends_with("Pester.psm1")).cloned())
                .or_else(|| places.first().cloned())
                .unwrap_or_default();
            Failure { message: field(e, "message").to_text(), exception: None, file, line, written: None, shown: (!shown.is_empty()).then_some(shown) }
        })
        .collect()
}

/// Whether a path PowerShell wrote back names this file (by the same text, or once links are followed).
fn same_file(written: &str, path: &Path) -> bool {
    written == crate::value::path_text(path) || std::fs::canonicalize(written).ok().is_some_and(|w| std::fs::canonicalize(path).ok() == Some(w))
}

/// Whether the block written at `line` of a file is a Context (else a Describe): by the first of the two named on
/// that line, or by where it is when neither is (PowerShell's Pester doesn't give it back).
fn is_context(text: &[String], line: usize, nested: bool) -> bool {
    let written = line.checked_sub(1).and_then(|l| text.get(l)).map(|l| l.to_lowercase()).unwrap_or_default();
    match (written.find("context"), written.find("describe")) {
        (Some(c), Some(d)) => c < d,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => nested,
    }
}

/// A file PowerShell's Pester ran, from what it wrote back, as the run's own: its blocks and tests with their results,
/// times and failures, or the failure of its discovery.
fn adopt(runner: &mut Runner, file: usize, container: &Value) {
    runner.files[file].foreign = true;
    runner.files[file].ms = number(field(container, "ms"));
    let errors = failures_of(&field(container, "errors"));
    let root = runner.files[file].root;
    // (A file whose discovery failed wasn't run; Pester keeps the blocks it found before, which the run leaves out)
    if !field(container, "executed").truthy() && !errors.is_empty() {
        runner.files[file].failed = errors.into_iter().next();
        return;
    }
    runner.blocks[root].errors = errors;
    for item in field(container, "items").into_items() {
        adopt_item(runner, file, root, &item);
    }
}

fn adopt_item(runner: &mut Runner, file: usize, parent: usize, item: &Value) {
    let line = field(item, "line").as_int().unwrap_or(0).max(0) as usize;
    let errors = failures_of(&field(item, "errors"));
    let ms = number(field(item, "ms"));
    if field(item, "test").truthy() {
        let outcome = outcome_of(&field(item, "result").to_text());
        runner.tests.push(TestNode {
            name: field(item, "name").to_text(),
            template: field(item, "template").to_text(),
            block: parent,
            body: std::rc::Rc::new(crate::ast::Block { stmts: Vec::new(), source: String::new() }),
            data: None,
            skip: outcome == Outcome::Skipped,
            line,
            selected: field(item, "ran").truthy(),
            outcome,
            ms,
            errors,
        });
        let id = runner.tests.len() - 1;
        runner.blocks[parent].items.push(Item::Test(id));
        return;
    }
    let nested = runner.blocks[parent].parent.is_some();
    let command = if is_context(&runner.files[file].text, line, nested) { "Context" } else { "Describe" };
    runner.blocks.push(BlockNode {
        name: field(item, "name").to_text(),
        template: field(item, "template").to_text(),
        command,
        parent: Some(parent),
        file,
        items: Vec::new(),
        before_all: Vec::new(),
        after_all: Vec::new(),
        before_each: Vec::new(),
        after_each: Vec::new(),
        data: None,
        skip: false,
        line,
        errors,
        shown: false,
        ms,
    });
    let id = runner.blocks.len() - 1;
    runner.blocks[parent].items.push(Item::Block(id));
    for child in field(item, "items").into_items() {
        adopt_item(runner, file, id, &child);
    }
}

/// Writes what PowerShell's Pester did with a block as the run writes its own: each test chosen, in order, and the
/// block's failure (tests a failed BeforeAll left unrun are named with it, not on their own).
fn replay_block(shell: &mut Shell, screen: &Screen, block: usize) {
    let Some((items, any)) = with_runner(shell, |r| {
        let mut tests = Vec::new();
        r.tests_in(block, &mut tests);
        (r.blocks[block].items.clone(), tests.iter().any(|&t| r.tests[t].selected))
    }) else {
        return;
    };
    if !any {
        return;
    }
    for item in items {
        match item {
            Item::Test(t) => {
                let Some((selected, unrun, of)) =
                    with_runner(shell, |r| (r.tests[t].selected, r.tests[t].outcome == Outcome::Failed && r.tests[t].errors.is_empty(), r.tests[t].block))
                else {
                    continue;
                };
                if selected && !unrun {
                    show_block(shell, screen, of);
                    test_end(shell, screen, t);
                }
            }
            Item::Block(b) => replay_block(shell, screen, b),
        }
    }
    block_end(shell, screen, block);
}

/// What PowerShell's Pester is asked to write back of each file it ran: the file, whether it ran, its result, time
/// and failures, and its blocks and tests in order, each with its names, line, result, time and failures (with the
/// lines Pester shows for them, from Pester's own ConvertTo-FailureLines when it has it).
const FILES_PROJECTION: &str = "function Get-ProxshLines($e) { try { $l = & (Get-Module Pester) { param($e) ConvertTo-FailureLines $e } $e; @($l.Message) + @($l.Trace) | ForEach-Object { \"$_\" } } catch { @() } }\nfunction Get-ProxshErrors($list) { @($list | Where-Object { $_ } | ForEach-Object { [ordered]@{ message = \"$_\"; trace = \"$($_.ScriptStackTrace)\"; lines = @(Get-ProxshLines $_) } }) }\nfunction Get-ProxshItem($i) { if (\"$($i.ItemType)\" -eq 'Test') { [ordered]@{ test = $true; template = $i.Name; name = $i.ExpandedName; line = $i.StartLine; result = \"$($i.Result)\"; ran = [bool]$i.ShouldRun; ms = [double]$i.Duration.TotalMilliseconds; errors = @(Get-ProxshErrors $i.ErrorRecord) } } else { [ordered]@{ test = $false; template = $i.Name; name = $i.ExpandedName; line = $i.StartLine; ms = [double]$i.Duration.TotalMilliseconds; errors = @(Get-ProxshErrors $i.ErrorRecord); items = @($i.Order | ForEach-Object { Get-ProxshItem $_ }) } } }\n$o = @($r.Containers | ForEach-Object { [ordered]@{ file = \"$($_.Item)\"; executed = [bool]$_.Executed; result = \"$($_.Result)\"; ms = [double]$_.Duration.TotalMilliseconds; errors = @(Get-ProxshErrors $_.ErrorRecord); items = @($_.Blocks | ForEach-Object { Get-ProxshItem $_ }) } })";

/// Runs the test files the translator refuses with PowerShell's own Pester, quietly, with the run's configuration
/// (its filters and SkipRun too) for those files alone, and gives what it wrote back of each file. A file missing
/// from it is one Pester didn't finish.
fn with_powershell_files(shell: &mut Shell, powershell: PowerShell, files: &[PathBuf]) -> Res<Vec<Value>> {
    let mut config = powershell.config.clone();
    put_setting(&mut config, "Run", "Path", Value::list(files.iter().map(|f| Value::Str(crate::value::path_text(f))).collect()));
    put_setting(&mut config, "Run", "ExcludePath", Value::list(Vec::new()));
    put_setting(&mut config, "Output", "Verbosity", Value::Str("None".into()));
    let dir = handover_dir(shell)?;
    let (config_path, result_path) = (dir.join("config.json"), dir.join("result.json"));
    std::fs::write(&config_path, crate::json::write(&Value::map(config), false)).map_err(|e| Flow::Error(format!("Invoke-Pester: {e}")))?;
    let script = format!(
        "{}\n{FILES_PROJECTION}\nConvertTo-Json -Depth 100 -InputObject $o | Set-Content -LiteralPath {} -Encoding utf8",
        handover_start(&config_path),
        quote_path(&result_path)
    );
    let args = vec![Value::Str("-NoProfile".into()), Value::Str("-NonInteractive".into()), Value::Str("-Command".into()), Value::Str(script)];
    let ran = shell.run_named(powershell.pwsh, args, vec![false; 4], None, &mut Out::Print);
    let text = std::fs::read_to_string(&result_path).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    ran?;
    Ok(crate::json::read(text.trim_start_matches('\u{feff}')).map(Value::into_items).unwrap_or_default())
}

/// A new folder for a hand-over's configuration and results.
fn handover_dir(shell: &mut Shell) -> Res<PathBuf> {
    let mut out_dir = Out::Capture(Vec::new());
    shell.run_named("tempdir", vec![Value::Str("--new".into()), Value::Str("proxsh-pester-".into())], vec![true, false], None, &mut out_dir)?;
    let Out::Capture(found) = out_dir else { unreachable!("captured") };
    Ok(PathBuf::from(found.first().map(Value::to_text).unwrap_or_default()))
}

fn quote_path(path: &Path) -> String {
    crate::translate::ps_quoted(&crate::value::path_text(path))
}

/// The start of a hand-over's script: Pester loaded, the configuration read, and the run's results kept as `$r`.
fn handover_start(config_path: &Path) -> String {
    format!(
        "$ErrorActionPreference = 'Stop'\nImport-Module Pester -MinimumVersion 5.0\n$h = Get-Content -Raw -LiteralPath {} | ConvertFrom-Json -AsHashtable\n$c = New-PesterConfiguration -Hashtable $h\n$c.Run.PassThru = $true\n$c.Run.Exit = $false\n$c.Run.Throw = $false\n$r = Invoke-Pester -Configuration $c",
        quote_path(config_path)
    )
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
