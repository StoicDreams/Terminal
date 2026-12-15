//! PowerShell's portable cmdlets beyond the usual ones, as Proxy Terminal's commands: variables by name, GUIDs,
//! temporary files, timing, Tee-Object, Compare-Object, Get-Unique, Invoke-Expression, data files and the like.

use super::*;

impl Emitter {
    /// The portable cmdlets; none when it isn't one of them.
    pub(super) fn portable_cmdlet(&mut self, lower: &str, args: &[Arg], redirects: &str) -> Option<Option<Vec<String>>> {
        let one = |text: String| Some(Some(vec![text]));
        let quiet = |b: &Bound| if b.quiet { " 2> /dev/null" } else { "" };
        match lower {
            "new-guid" => {
                let b = self.bind("New-Guid", args, &[sw(&["Empty"]), p(&["InputObject"])], &[]);
                if b.has("InputObject") {
                    self.problem("New-Guid -InputObject");
                    return Some(None);
                }
                // (A Guid object: its Guid property, and itself as text)
                let source = if b.has("Empty") { "echo \"00000000-0000-0000-0000-000000000000\"" } else { "guid --v7" };
                Some(Some(vec![source.to_string(), format!("each {{ object {{Guid: $it, ToString: $it}} }}{redirects}")]))
            }
            "new-temporaryfile" => {
                self.bind("New-TemporaryFile", args, &[], &[]);
                one(format!("stat (tempfile){redirects}"))
            }
            "new-temporarydirectory" => {
                self.bind("New-TemporaryDirectory", args, &[], &[]);
                one(format!("stat (tempdir --new){redirects}"))
            }
            "get-executionpolicy" => {
                let b = self.bind("Get-ExecutionPolicy", args, &[p(&["Scope"]), sw(&["List"])], &["Scope"]);
                // (Proxy Terminal runs every script it's given, as an Unrestricted policy does, on every computer)
                if b.has("List") {
                    let rows: Vec<String> = ["MachinePolicy", "UserPolicy", "Process", "CurrentUser", "LocalMachine"]
                        .iter()
                        .map(|s| format!("(object {{Scope: \"{s}\", ExecutionPolicy: \"Unrestricted\", PSView: [-13, -15]}})"))
                        .collect();
                    return one(format!("echo ([{}]){redirects}", rows.join(", ")));
                }
                one(format!("echo \"Unrestricted\"{redirects}"))
            }
            "set-executionpolicy" => {
                let b = self.bind("Set-ExecutionPolicy", args, &[p(&["ExecutionPolicy"]), p(&["Scope"]), sw(&["Force"])], &["ExecutionPolicy", "Scope"]);
                // (The process's own policy means nothing where every script runs; PowerShell has none to set but on
                // Windows. A user's or the computer's is kept for PowerShell itself, which isn't Proxy Terminal's)
                if !b.get("Scope").and_then(literal_text).is_some_and(|s| s.eq_ignore_ascii_case("Process")) {
                    self.problem("Set-ExecutionPolicy for a scope other than Process");
                    return Some(None);
                }
                one(format!("if $os != \"windows\" {{ error \"Operation is not supported on this platform.\"{} }}{redirects}", quiet(&b)))
            }
            "unblock-file" => {
                let b = self.bind("Unblock-File", args, &[p(&["Path"]), p(&["LiteralPath"])], &["Path"]);
                let Some(path) = self.path_or_literal(&b) else {
                    self.problem("Unblock-File without a path");
                    return Some(None);
                };
                one(format!("unblock {path}{}{redirects}", quiet(&b)))
            }
            "get-uiculture" => {
                self.bind("Get-UICulture", args, &[], &[]);
                one(format!("object {{LCID: 1033, Name: \"en-US\", DisplayName: \"English (United States)\", ToString: \"en-US\", PSView: [16, 16]}}{redirects}"))
            }
            "measure-command" => {
                let b = self.bind("Measure-Command", args, &[p(&["Expression"]), p(&["InputObject"])], &["Expression"]);
                let Some(Expr::ScriptBlock(block)) = b.get("Expression").cloned() else {
                    self.problem("Measure-Command without a script block");
                    return Some(None);
                };
                // (The block runs in this scope, its output dropped, as Measure-Command runs it; piped values each
                // run it as $_)
                self.made += 1;
                let start = format!("ps_start{}", self.made);
                if !self.first_stage || b.has("InputObject") {
                    let body = self.it_block(&block);
                    let input = b.get("InputObject").cloned().map(|i| format!("echo {} | ", self.word(&i))).unwrap_or_default();
                    return Some(Some(vec![format!("{input}each --begin {{ let {start} = (date) }} --end {{ (date) - ${start} }} {{ run {body} | ignore }}{redirects}")]));
                }
                let body = self.braces(&block);
                one(format!("run {{ let {start} = (date); run {body} | ignore; (date) - ${start} }}{redirects}"))
            }
            "tee-object" | "tee" => {
                let b = self.bind("Tee-Object", args, &[p(&["FilePath", "Path"]), p(&["LiteralPath"]), p(&["Variable"]), p(&["InputObject"]), sw(&["Append"])], &["FilePath"]);
                let mut text = String::from("tee");
                if b.has("Append") {
                    text.push_str(" -a");
                }
                if let Some(name) = b.get("Variable").cloned() {
                    let Some(name) = literal_text(&name) else {
                        self.problem("Tee-Object -Variable named by a value");
                        return Some(None);
                    };
                    text.push_str(&format!(" --var {}", self.var_name(&name)));
                }
                if let Some(path) = b.get("FilePath").or_else(|| b.get("LiteralPath")).cloned() {
                    text.push_str(&format!(" {}", self.word(&path)));
                }
                if !b.has("Variable") && !b.has("FilePath") && !b.has("LiteralPath") {
                    self.problem("Tee-Object without a file or variable");
                    return Some(None);
                }
                let input = b.get("InputObject").cloned().map(|i| format!("echo {} | ", self.word(&i))).unwrap_or_default();
                one(format!("{input}{text}{}{redirects}", quiet(&b)))
            }
            "get-unique" | "gu" => {
                let b = self.bind("Get-Unique", args, &[p(&["InputObject"]), sw(&["AsString"]), sw(&["OnType"]), sw(&["CaseInsensitive"])], &[]);
                // (-InputObject is one object, which is unique)
                if let Some(input) = b.get("InputObject").cloned() {
                    return one(format!("echo {}{redirects}", self.word(&input)));
                }
                let mut text = String::from("unique --adjacent");
                for (key, flag) in [("AsString", " --as-string"), ("OnType", " --on-type"), ("CaseInsensitive", " -i")] {
                    if b.has(key) {
                        text.push_str(flag);
                    }
                }
                one(format!("{text}{redirects}"))
            }
            "set-variable" | "set" | "new-variable" | "nv" | "sv" => {
                let new = matches!(lower, "new-variable" | "nv");
                let cmdlet = if new { "New-Variable" } else { "Set-Variable" };
                let b = self.bind(
                    cmdlet,
                    args,
                    &[p(&["Name"]), p(&["Value"]), p(&["Scope"]), sw(&["PassThru"]), sw(&["Force"]), p(&["Option"]), p(&["Description"]), p(&["Visibility"]), p(&["Include"]), p(&["Exclude"])],
                    &["Name", "Value"],
                );
                for unsupported in ["Include", "Exclude", "Visibility"] {
                    if b.has(unsupported) {
                        self.problem(format!("{cmdlet} -{unsupported}"));
                    }
                }
                if let Some(option) = b.get("Option").cloned()
                    && !literal_text(&option).is_some_and(|o| o.eq_ignore_ascii_case("None"))
                {
                    self.problem(format!("{cmdlet} -Option other than None"));
                }
                let Some(name) = b.get("Name").cloned() else {
                    self.problem(format!("{cmdlet} without a name"));
                    return Some(None);
                };
                let Some(scope) = self.variable_scope(cmdlet, &b) else { return Some(None) };
                let value = b.get("Value").cloned().map(|v| self.value_word(&v)).unwrap_or_else(|| "null".into());
                // (A name written as it is, set as the script sets one; else by its name as the script runs)
                if let Some(written) = literal_text(&name).filter(|n| !crate::glob::is_pattern(n))
                    && !new
                    && !b.has("PassThru")
                {
                    // (-Scope Script is the running script's, as `$script:` is, 2026-12-10: it was the outermost scope's)
                    let keyword = match scope {
                        Some("Global") => "global",
                        Some(_) => "script",
                        None => "let",
                    };
                    return one(format!("{keyword} {} = {value}", self.var_name(&written)));
                }
                let action = if new { "new" } else { "set" };
                let mut text = format!("ps-var {action}");
                if let Some(scope) = scope {
                    text.push_str(&format!(" --scope {scope}"));
                }
                if b.has("PassThru") {
                    text.push_str(" --passthru");
                }
                if b.has("Force") && new {
                    text.push_str(" --force");
                }
                one(format!("{text} {} {value}{}{redirects}", self.word(&name), quiet(&b)))
            }
            "get-variable" | "gv" | "clear-variable" | "clv" => {
                let clear = matches!(lower, "clear-variable" | "clv");
                let cmdlet = if clear { "Clear-Variable" } else { "Get-Variable" };
                let b = self.bind(cmdlet, args, &[p(&["Name"]), sw(&["ValueOnly"]), p(&["Scope"]), sw(&["PassThru"]), sw(&["Force"]), p(&["Include"]), p(&["Exclude"])], &["Name"]);
                for unsupported in ["Include", "Exclude"] {
                    if b.has(unsupported) {
                        self.problem(format!("{cmdlet} -{unsupported}"));
                    }
                }
                // (Every variable is PowerShell's own automatic ones too, which the translation hasn't)
                let Some(name) = b.get("Name").cloned() else {
                    self.problem(format!("{cmdlet} without a name"));
                    return Some(None);
                };
                let Some(scope) = self.variable_scope(cmdlet, &b) else { return Some(None) };
                let mut text = format!("ps-var {}", if clear { "clear" } else { "get" });
                if let Some(scope) = scope {
                    text.push_str(&format!(" --scope {scope}"));
                }
                if b.has("ValueOnly") {
                    text.push_str(" --value-only");
                }
                if b.has("PassThru") {
                    text.push_str(" --passthru");
                }
                one(format!("{text} {}{}{redirects}", self.text_word(&name), quiet(&b)))
            }
            "invoke-expression" | "iex" => {
                let b = self.bind("Invoke-Expression", args, &[p(&["Command"])], &["Command"]);
                // (Text written in the script is translated with it; text made as it runs, as it runs. Either runs
                // in this scope, as Invoke-Expression runs it)
                match b.get("Command").cloned() {
                    Some(command) => {
                        if let Some(text) = literal_text(&command)
                            && let Ok(block) = super::super::powershell::parse(&text)
                        {
                            let body = self.braces(&block);
                            return one(format!("run {body}{redirects}"));
                        }
                        one(format!("run (ps-block {}){redirects}", self.word(&command)))
                    }
                    None => one(format!("each {{ run (ps-block $it) }}{redirects}")),
                }
            }
            "convert-path" | "cvpa" => {
                let b = self.bind("Convert-Path", args, &[p(&["Path"]), p(&["LiteralPath", "PSPath"])], &["Path"]);
                let path = self.path_or_literal(&b).map(|p| format!(" {p}")).unwrap_or_default();
                one(format!("realpath{path}{}{redirects}", quiet(&b)))
            }
            "clear-content" | "clc" => {
                let b = self.bind("Clear-Content", args, &[p(&["Path"]), p(&["LiteralPath", "PSPath"]), sw(&["Force"]), p(&["Filter"]), p(&["Include"]), p(&["Exclude"]), p(&["Stream"])], &["Path"]);
                for unsupported in ["Filter", "Include", "Exclude", "Stream"] {
                    if b.has(unsupported) {
                        self.problem(format!("Clear-Content -{unsupported}"));
                    }
                }
                let Some(path) = self.path_or_literal(&b) else {
                    self.problem("Clear-Content without a path");
                    return Some(None);
                };
                one(format!("truncate {path}{}{redirects}", quiet(&b)))
            }
            "clear-item" | "cli" => {
                let b = self.bind("Clear-Item", args, &[p(&["Path"]), p(&["LiteralPath"]), sw(&["Force"]), p(&["Filter"]), p(&["Include"]), p(&["Exclude"])], &["Path"]);
                let Some(path) = b.get("Path").or_else(|| b.get("LiteralPath")).and_then(literal_text) else {
                    self.problem("Clear-Item of a path made as the script runs");
                    return Some(None);
                };
                // (An environment variable or variable is emptied; files have nothing Clear-Item clears)
                let lower_path = path.to_lowercase();
                if let Some(name) = lower_path.strip_prefix("env:").map(|_| &path[4..]) {
                    // (`unset` takes a name, so text that isn't one is refused: it was written as it was, and ran)
                    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                        self.problem(format!("Clear-Item of the environment variable {}", quote(name)));
                        return Some(None);
                    }
                    return one(format!("unset {name}"));
                }
                if let Some(name) = lower_path.strip_prefix("variable:").map(|_| &path[9..]) {
                    return one(format!("let {} = null", self.var_name(name)));
                }
                one(format!("error \"Provider operation stopped because the provider does not support this operation.\"{}{redirects}", quiet(&b)))
            }
            "invoke-item" | "ii" => {
                let b = self.bind("Invoke-Item", args, &[p(&["Path"]), p(&["LiteralPath"]), p(&["Filter"]), p(&["Include"]), p(&["Exclude"])], &["Path"]);
                for unsupported in ["Filter", "Include", "Exclude"] {
                    if b.has(unsupported) {
                        self.problem(format!("Invoke-Item -{unsupported}"));
                    }
                }
                let Some(path) = self.path_or_literal(&b) else {
                    self.problem("Invoke-Item without a path");
                    return Some(None);
                };
                // (Each file opened with the program the computer opens it with)
                one(format!("for ps_item in (realpath {path}) {{ start $ps_item }}{}{redirects}", quiet(&b)))
            }
            "convertfrom-stringdata" => {
                let b = self.bind("ConvertFrom-StringData", args, &[p(&["StringData"]), p(&["Delimiter"])], &["StringData"]);
                let mut text = String::from("from-string-data");
                if let Some(d) = b.get("Delimiter").cloned() {
                    text.push_str(&format!(" -d {}", self.word(&d)));
                }
                if let Some(data) = b.get("StringData").cloned() {
                    text.push_str(&format!(" {}", self.word(&data)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "test-json" => {
                let b = self.bind("Test-Json", args, &[p(&["Json"]), p(&["Path"]), p(&["LiteralPath"]), p(&["Schema"]), p(&["SchemaFile"]), p(&["Options"])], &["Json"]);
                for unsupported in ["Schema", "SchemaFile", "Options"] {
                    if b.has(unsupported) {
                        self.problem(format!("Test-Json -{unsupported}"));
                    }
                }
                let text = match (b.get("Json").cloned(), b.get("Path").or_else(|| b.get("LiteralPath")).cloned()) {
                    (Some(json), _) => format!("test-json {}", self.word(&json)),
                    (None, Some(path)) => format!("test-json --path {}", self.word(&path)),
                    _ => "test-json".into(),
                };
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "get-securerandom" => {
                let b = self.bind("Get-SecureRandom", args, &[p(&["Maximum"]), p(&["Minimum"]), p(&["InputObject"]), p(&["Count"]), sw(&["Shuffle"])], &["Maximum"]);
                let mut text = String::from("random --secure");
                for (key, flag) in [("Minimum", "--min"), ("Maximum", "--max"), ("Count", "--count")] {
                    if let Some(value) = b.get(key).cloned() {
                        text.push_str(&format!(" {flag} {}", self.word(&value)));
                    }
                }
                if b.has("Shuffle") {
                    text.push_str(" --count 2147483647");
                }
                // (A list given is its items to pick from, as it is piped)
                if let Some(input) = b.get("InputObject").cloned() {
                    text.push_str(&format!(" {}", self.word(&input)));
                }
                one(format!("{text}{redirects}"))
            }
            "get-uptime" => {
                let b = self.bind("Get-Uptime", args, &[sw(&["Since"])], &[]);
                let since = if b.has("Since") { " --since" } else { "" };
                one(format!("uptime{since}{}{redirects}", quiet(&b)))
            }
            "get-verb" => {
                let b = self.bind("Get-Verb", args, &[p(&["Verb"]), p(&["Group"])], &["Verb"]);
                let mut text = String::from("verbs");
                if let Some(verb) = b.get("Verb").cloned() {
                    text.push_str(&format!(" --verb {}", self.text_word(&verb)));
                }
                if let Some(group) = b.get("Group").cloned() {
                    text.push_str(&format!(" --group {}", self.word(&group)));
                }
                one(format!("{text}{redirects}"))
            }
            "compare-object" => {
                let b = self.bind(
                    "Compare-Object",
                    args,
                    &[p(&["ReferenceObject"]), p(&["DifferenceObject"]), p(&["Property"]), p(&["SyncWindow"]), sw(&["IncludeEqual"]), sw(&["ExcludeDifferent"]), sw(&["PassThru"]), sw(&["CaseSensitive"]), p(&["Culture"])],
                    &["ReferenceObject", "DifferenceObject"],
                );
                if b.has("Culture") {
                    self.problem("Compare-Object -Culture");
                }
                let Some(reference) = b.get("ReferenceObject").cloned() else {
                    self.problem("Compare-Object without -ReferenceObject");
                    return Some(None);
                };
                let mut text = String::from("compare");
                for (key, flag) in [("IncludeEqual", " --include-equal"), ("ExcludeDifferent", " --exclude-different"), ("PassThru", " --passthru"), ("CaseSensitive", " -c")] {
                    if b.has(key) {
                        text.push_str(flag);
                    }
                }
                if let Some(window) = b.get("SyncWindow").cloned() {
                    text.push_str(&format!(" --sync {}", self.word(&window)));
                }
                if let Some(property) = b.get("Property").cloned() {
                    if !matches!(property, Expr::Array(_)) && literal_text(&property).is_none() {
                        self.problem("Compare-Object -Property other than names");
                    }
                    text.push_str(&format!(" --property {}", self.word(&property)));
                }
                text.push_str(&format!(" (list {})", self.word(&reference)));
                if let Some(difference) = b.get("DifferenceObject").cloned() {
                    text.push_str(&format!(" (list {})", self.word(&difference)));
                } else if self.first_stage {
                    self.problem("Compare-Object without -DifferenceObject");
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "import-powershelldatafile" => {
                let b = self.bind("Import-PowerShellDataFile", args, &[p(&["Path"]), p(&["LiteralPath"]), sw(&["SkipLimitCheck"])], &["Path"]);
                let Some(path) = b.get("Path").or_else(|| b.get("LiteralPath")).cloned() else {
                    self.problem("Import-PowerShellDataFile without a path");
                    return Some(None);
                };
                one(format!("from-psd1 --path {}{}{redirects}", self.word(&path), quiet(&b)))
            }
            "import-localizeddata" => {
                let b = self.bind("Import-LocalizedData", args, &[p(&["BindingVariable", "Variable"]), p(&["UICulture"]), p(&["BaseDirectory"]), p(&["FileName"]), p(&["SupportedCommand"])], &["BindingVariable", "UICulture"]);
                if b.has("SupportedCommand") {
                    self.problem("Import-LocalizedData -SupportedCommand");
                }
                // (By default the script's own folder and name, as PowerShell finds them)
                let dir = b.get("BaseDirectory").cloned().map(|d| self.word(&d)).unwrap_or_else(|| "$scriptdir".into());
                let file = b.get("FileName").cloned().map(|f| self.word(&f)).unwrap_or_else(|| "(basename --stem $scriptpath)".into());
                let culture = b.get("UICulture").cloned().map(|c| format!(" --culture {}", self.word(&c))).unwrap_or_default();
                let read = format!("from-psd1 --localized --dir {dir} --file {file}{culture}{}", quiet(&b));
                match b.get("BindingVariable").cloned() {
                    Some(name) => {
                        let Some(name) = literal_text(&name) else {
                            self.problem("Import-LocalizedData -BindingVariable named by a value");
                            return Some(None);
                        };
                        one(format!("let {} = ({read}){redirects}", self.var_name(&name)))
                    }
                    None => one(format!("{read}{redirects}")),
                }
            }
            "switch-process" => {
                let b = self.bind("Switch-Process", args, &[p(&["WithCommand"])], &["WithCommand"]);
                // (The program takes this one's place: it runs, and the script ends with its exit code)
                let words: Vec<Expr> = match b.get("WithCommand").cloned() {
                    Some(Expr::Array(items)) => items.into_iter().chain(b.rest().iter().cloned()).collect(),
                    Some(one) => std::iter::once(one).chain(b.rest().iter().cloned()).collect(),
                    None => {
                        self.problem("Switch-Process without a program");
                        return Some(None);
                    }
                };
                let words: Vec<String> = words.iter().map(|w| self.word(w)).collect();
                one(format!("run {}{redirects}; exit $exitcode", words.join(" ")))
            }
            "add-member" => {
                // (Add-Member -InputObject: the object named, as one piped to it)
                let input = args.iter().position(|a| matches!(a, Arg::Param(n, _) if n.len() >= 2 && "inputobject".starts_with(&n.to_lowercase())));
                let at = input?;
                let (target, rest): (Expr, Vec<Arg>) = match &args[at] {
                    Arg::Param(_, Some(value)) => (value.clone(), args.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, a)| a.clone()).collect()),
                    _ => match args.get(at + 1) {
                        Some(Arg::Value(value)) => (value.clone(), args.iter().enumerate().filter(|(i, _)| *i != at && *i != at + 1).map(|(_, a)| a.clone()).collect()),
                        _ => {
                            self.problem("Add-Member -InputObject without a value");
                            return Some(None);
                        }
                    },
                };
                match self.add_member(&target, &rest) {
                    Some(text) => one(format!("{text}{redirects}")),
                    None => {
                        self.problem("Add-Member -InputObject of something other than a variable");
                        Some(None)
                    }
                }
            }
            "new-alias" | "nal" | "set-alias" | "sal" => {
                let new = matches!(lower, "new-alias" | "nal");
                let cmdlet = if new { "New-Alias" } else { "Set-Alias" };
                let b = self.bind(cmdlet, args, &[p(&["Name"]), p(&["Value"]), p(&["Description"]), p(&["Option"]), sw(&["PassThru"]), p(&["Scope"]), sw(&["Force"])], &["Name", "Value"]);
                if b.has("Description") {
                    self.problem(format!("{cmdlet} -Description"));
                }
                let option = match b.get("Option").map(literal_text) {
                    None => None,
                    Some(Some(o)) if ["none", "readonly", "allscope"].contains(&o.to_lowercase().as_str()) => Some(o),
                    _ => {
                        self.problem(format!("{cmdlet} -Option other than None, ReadOnly or AllScope"));
                        None
                    }
                };
                // (Its name written as it is, so the script's calls by it are translated as the command it names)
                let (Some(name), Some(value)) = (b.get("Name").and_then(literal_text), b.get("Value").and_then(literal_text)) else {
                    self.problem(format!("{cmdlet} of a name or command made as the script runs"));
                    return Some(None);
                };
                self.aliases.insert(name.to_lowercase(), value.clone());
                let mut text = format!("ps-alias {}", if new { "new" } else { "set" });
                if b.has("PassThru") {
                    text.push_str(" --passthru");
                }
                if b.has("Force") {
                    text.push_str(" --force");
                }
                if let Some(option) = option {
                    text.push_str(&format!(" --option {option}"));
                }
                one(format!("{text} {} {}{}{redirects}", quote(&name), quote(&value), quiet(&b)))
            }
            "get-alias" | "gal" => {
                let b = self.bind("Get-Alias", args, &[p(&["Name"]), p(&["Definition"]), p(&["Exclude"]), p(&["Scope"])], &["Name"]);
                let mut text = String::from("ps-alias get");
                for (key, flag) in [("Definition", "--definition"), ("Exclude", "--exclude")] {
                    if let Some(value) = b.get(key).cloned() {
                        text.push_str(&format!(" {flag} {}", self.text_word(&value)));
                    }
                }
                if let Some(name) = b.get("Name").cloned() {
                    text.push_str(&format!(" {}", self.text_word(&name)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "remove-alias" => {
                let b = self.bind("Remove-Alias", args, &[p(&["Name"]), p(&["Scope"]), sw(&["Force"])], &["Name"]);
                let Some(name) = b.get("Name").cloned() else {
                    self.problem("Remove-Alias without a name");
                    return Some(None);
                };
                let names: Vec<String> = match &name {
                    Expr::Array(items) => items.iter().filter_map(literal_text).collect(),
                    other => literal_text(other).into_iter().collect(),
                };
                names.iter().for_each(|n| {
                    self.aliases.remove(&n.to_lowercase());
                });
                let force = if b.has("Force") { " --force" } else { "" };
                one(format!("ps-alias remove{force} {}{}{redirects}", self.text_word(&name), quiet(&b)))
            }
            "export-alias" | "epal" => {
                let b = self.bind(
                    "Export-Alias",
                    args,
                    &[p(&["Path"]), p(&["LiteralPath"]), p(&["Name"]), p(&["As"]), sw(&["Append"]), sw(&["Force"]), sw(&["NoClobber"]), p(&["Description"]), p(&["Scope"]), sw(&["PassThru"])],
                    &["Path", "Name"],
                );
                for unsupported in ["NoClobber", "Description", "PassThru"] {
                    if b.has(unsupported) {
                        self.problem(format!("Export-Alias -{unsupported}"));
                    }
                }
                let Some(path) = b.get("Path").or_else(|| b.get("LiteralPath")).cloned() else {
                    self.problem("Export-Alias without a path");
                    return Some(None);
                };
                let mut text = String::from("ps-alias export");
                match b.get("As").map(|a| literal_text(a).map(|t| t.to_lowercase())) {
                    None => {}
                    Some(Some(a)) if a == "csv" => {}
                    Some(Some(a)) if a == "script" => text.push_str(" --as-script"),
                    _ => self.problem("Export-Alias -As other than Csv or Script"),
                }
                if b.has("Append") {
                    text.push_str(" -a");
                }
                if let Some(name) = b.get("Name").cloned() {
                    text.push_str(&format!(" --name {}", self.text_word(&name)));
                }
                one(format!("{text} {}{}{redirects}", self.word(&path), quiet(&b)))
            }
            "import-alias" | "ipal" => {
                let b = self.bind("Import-Alias", args, &[p(&["Path"]), p(&["LiteralPath"]), sw(&["Force"]), p(&["Scope"]), sw(&["PassThru"])], &["Path"]);
                if b.has("PassThru") {
                    self.problem("Import-Alias -PassThru");
                }
                let Some(path) = b.get("Path").or_else(|| b.get("LiteralPath")).cloned() else {
                    self.problem("Import-Alias without a path");
                    return Some(None);
                };
                let force = if b.has("Force") { " --force" } else { "" };
                one(format!("ps-alias import{force} {}{}{redirects}", self.word(&path), quiet(&b)))
            }
            "get-host" => {
                self.bind("Get-Host", args, &[], &[]);
                one(format!("ps-host{redirects}"))
            }
            "format-hex" | "fhx" => {
                let b = self.bind("Format-Hex", args, &[p(&["Path"]), p(&["LiteralPath"]), p(&["InputObject"]), p(&["Encoding"]), p(&["Count"]), p(&["Offset"]), sw(&["Raw"])], &["Path"]);
                let mut text = String::from("hex");
                if let Some(encoding) = b.get("Encoding").cloned() {
                    text.push_str(&format!(" -e {}", self.word(&encoding)));
                }
                for (key, flag) in [("Count", "--count"), ("Offset", "--offset")] {
                    if let Some(value) = b.get(key).cloned() {
                        text.push_str(&format!(" {flag} {}", self.word(&value)));
                    }
                }
                if let Some(path) = self.path_or_literal(&b) {
                    text.push_str(&format!(" --path {path}"));
                } else if let Some(input) = b.get("InputObject").cloned() {
                    text.push_str(&format!(" {}", self.value_word(&input)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "compress-archive" => {
                let b = self.bind(
                    "Compress-Archive",
                    args,
                    &[p(&["Path"]), p(&["LiteralPath", "PSPath"]), p(&["DestinationPath"]), p(&["CompressionLevel"]), sw(&["Update"]), sw(&["Force"]), sw(&["PassThru"])],
                    &["Path", "DestinationPath"],
                );
                let Some(dest) = b.get("DestinationPath").cloned() else {
                    self.problem("Compress-Archive without -DestinationPath");
                    return Some(None);
                };
                let mut text = String::from("zip");
                for (key, flag) in [("Update", " --update"), ("Force", " --force"), ("PassThru", " --passthru")] {
                    if b.has(key) {
                        text.push_str(flag);
                    }
                }
                match b.get("CompressionLevel").map(|l| literal_text(l).map(|t| t.to_lowercase())) {
                    None => {}
                    Some(Some(level)) if level == "nocompression" => text.push_str(" --store"),
                    Some(Some(level)) if level == "optimal" || level == "fastest" => {}
                    _ => self.problem("Compress-Archive -CompressionLevel other than Optimal, Fastest or NoCompression"),
                }
                text.push_str(&format!(" {}", self.word(&dest)));
                if let Some(paths) = self.path_or_literal(&b) {
                    text.push_str(&format!(" {paths}"));
                } else if self.first_stage {
                    self.problem("Compress-Archive without a path");
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "expand-archive" => {
                let b = self.bind("Expand-Archive", args, &[p(&["Path"]), p(&["LiteralPath", "PSPath"]), p(&["DestinationPath"]), sw(&["Force"]), sw(&["PassThru"])], &["Path", "DestinationPath"]);
                let mut text = String::from("unzip");
                for (key, flag) in [("Force", " --force"), ("PassThru", " --passthru")] {
                    if b.has(key) {
                        text.push_str(flag);
                    }
                }
                let Some(path) = self.path_or_literal(&b) else {
                    self.problem("Expand-Archive without a path");
                    return Some(None);
                };
                text.push_str(&format!(" {path}"));
                if let Some(dest) = b.get("DestinationPath").cloned() {
                    text.push_str(&format!(" {}", self.word(&dest)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "start-job" | "sajb" | "start-threadjob" => {
                let thread = lower == "start-threadjob";
                let cmdlet = if thread { "Start-ThreadJob" } else { "Start-Job" };
                let b = self.bind(
                    cmdlet,
                    args,
                    &[
                        p(&["ScriptBlock", "Command"]),
                        p(&["FilePath"]),
                        p(&["LiteralPath", "PSPath"]),
                        p(&["ArgumentList", "Args"]),
                        p(&["Name"]),
                        p(&["WorkingDirectory"]),
                        p(&["InitializationScript"]),
                        p(&["InputObject"]),
                        p(&["Credential"]),
                        p(&["Authentication"]),
                        p(&["PSVersion"]),
                        sw(&["RunAs32"]),
                        p(&["DefinitionName"]),
                        p(&["DefinitionPath"]),
                        p(&["Type"]),
                        p(&["ThrottleLimit"]),
                        p(&["StreamingHost"]),
                    ],
                    &["ScriptBlock"],
                );
                for unsupported in ["InitializationScript", "InputObject", "Credential", "Authentication", "PSVersion", "RunAs32", "DefinitionName", "DefinitionPath", "Type", "StreamingHost"] {
                    if b.has(unsupported) {
                        self.problem(format!("{cmdlet} -{unsupported}"));
                    }
                }
                // (The block is the job's own script: its param() its parameters, $using: the starting script's
                // variables as they were)
                let mut usings = Vec::new();
                let script = match (b.get("ScriptBlock").cloned(), b.get("FilePath").or_else(|| b.get("LiteralPath")).cloned()) {
                    (Some(Expr::ScriptBlock(block)), _) => {
                        let (params, body) = block_params(&block);
                        let saved = (self.usings.replace(Vec::new()), self.indent, self.it, self.catch, self.in_process);
                        self.indent = 0;
                        self.it = false;
                        self.catch = false;
                        self.in_process = false;
                        let mut lines = Vec::new();
                        if !params.is_empty() || params.advanced {
                            lines.push(format!("params({})", self.params(&params)));
                        }
                        lines.extend(self.statements(&body));
                        usings = self.usings.take().unwrap_or_default();
                        (self.usings, self.indent, self.it, self.catch, self.in_process) = saved;
                        // (Without the statements' line marks, which would be read as part of the job's commands)
                        without_marks(lines.join("\n"))
                    }
                    (None, Some(path)) => format!("run {} (splat $args)", self.word(&path)),
                    _ => {
                        self.problem(format!("{cmdlet} without a script block written as one"));
                        return Some(None);
                    }
                };
                let mut text = String::from("job start");
                if thread {
                    text.push_str(" --thread");
                }
                if let Some(name) = b.get("Name").cloned() {
                    text.push_str(&format!(" --name {}", self.word(&name)));
                }
                if let Some(dir) = b.get("WorkingDirectory").cloned() {
                    text.push_str(&format!(" --dir {}", self.word(&dir)));
                }
                if !usings.is_empty() {
                    let entries: Vec<String> = usings
                        .iter()
                        .map(|u| {
                            let value = self.expr(&Expr::Var(Var { name: u.name.clone(), scope: None })).text;
                            format!("{}: {value}", self.var_name(&u.name))
                        })
                        .collect();
                    text.push_str(&format!(" --using {{{}}}", entries.join(", ")));
                }
                if let Some(list) = b.get("ArgumentList").cloned() {
                    text.push_str(&format!(" --args (list {})", self.value_word(&list)));
                }
                one(format!("{text} {}{}{redirects}", quote(&script), quiet(&b)))
            }
            "get-job" | "gjb" => {
                let b = self.bind(
                    "Get-Job",
                    args,
                    &[p(&["Id"]), p(&["Name"]), p(&["State"]), p(&["Command"]), p(&["InstanceId"]), sw(&["IncludeChildJob"]), p(&["ChildJobState"]), p(&["HasMoreData"]), p(&["Before"]), p(&["After"]), p(&["Newest"]), p(&["Filter"])],
                    &["Id"],
                );
                for unsupported in ["Command", "InstanceId", "IncludeChildJob", "ChildJobState", "HasMoreData", "Before", "After", "Newest", "Filter"] {
                    if b.has(unsupported) {
                        self.problem(format!("Get-Job -{unsupported}"));
                    }
                }
                let mut text = String::from("job get");
                if let Some(id) = b.get("Id").cloned() {
                    text.push_str(&format!(" --id {}", self.value_word(&id)));
                }
                if let Some(name) = b.get("Name").cloned() {
                    text.push_str(&format!(" --name {}", self.text_word(&name)));
                }
                if let Some(state) = b.get("State").cloned() {
                    text.push_str(&format!(" --state {}", self.word(&state)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "wait-job" | "wjb" | "receive-job" | "rcjb" | "stop-job" | "spjb" | "remove-job" | "rjb" => {
                let (cmdlet, action) = match lower {
                    "wait-job" | "wjb" => ("Wait-Job", "wait"),
                    "receive-job" | "rcjb" => ("Receive-Job", "receive"),
                    "stop-job" | "spjb" => ("Stop-Job", "stop"),
                    _ => ("Remove-Job", "remove"),
                };
                let b = self.bind(
                    cmdlet,
                    args,
                    &[
                        p(&["Job"]),
                        p(&["Id"]),
                        p(&["Name"]),
                        p(&["Timeout"]),
                        sw(&["Any"]),
                        sw(&["Wait"]),
                        sw(&["Keep"]),
                        sw(&["AutoRemoveJob"]),
                        sw(&["Force"]),
                        sw(&["PassThru"]),
                        sw(&["NoRecurse"]),
                        p(&["State"]),
                        p(&["Filter"]),
                        p(&["InstanceId"]),
                        sw(&["WriteJobInResults"]),
                        sw(&["WriteEvents"]),
                        p(&["Location"]),
                        p(&["Session"]),
                        p(&["ComputerName"]),
                    ],
                    &["Job"],
                );
                let allowed: &[&str] = match action {
                    "wait" => &["Timeout", "Any", "Force"],
                    "receive" => &["Wait", "Keep", "AutoRemoveJob", "NoRecurse"],
                    "stop" => &["PassThru"],
                    _ => &["Force", "State"],
                };
                for key in ["Timeout", "Any", "Wait", "Keep", "AutoRemoveJob", "Force", "PassThru", "NoRecurse", "State", "Filter", "InstanceId", "WriteJobInResults", "WriteEvents", "Location", "Session", "ComputerName"] {
                    if b.has(key) && !allowed.contains(&key) {
                        self.problem(format!("{cmdlet} -{key}"));
                    }
                }
                let mut text = format!("job {action}");
                for (key, flag) in [("Any", " --any"), ("Wait", " --wait"), ("Keep", " --keep"), ("AutoRemoveJob", " --auto-remove"), ("PassThru", " --passthru")] {
                    if b.has(key) {
                        text.push_str(flag);
                    }
                }
                if action == "remove" && b.has("Force") {
                    text.push_str(" --force");
                }
                if let Some(timeout) = b.get("Timeout").cloned() {
                    text.push_str(&format!(" --timeout {}", self.value_word(&timeout)));
                }
                if let Some(id) = b.get("Id").cloned() {
                    text.push_str(&format!(" --id {}", self.value_word(&id)));
                }
                if let Some(name) = b.get("Name").cloned() {
                    text.push_str(&format!(" --name {}", self.text_word(&name)));
                }
                if let Some(job) = b.get("Job").cloned() {
                    text.push_str(&format!(" {}", self.word(&job)));
                }
                // (Remove-Job -State: the jobs in that state)
                let mut stages = Vec::new();
                if let Some(state) = b.get("State").cloned() {
                    stages.push(format!("job get --state {}", self.word(&state)));
                }
                stages.push(format!("{text}{}", quiet(&b)));
                stages.last_mut().into_iter().for_each(|last| last.push_str(redirects));
                Some(Some(stages))
            }
            "test-connection" => {
                let b = self.bind(
                    "Test-Connection",
                    args,
                    &[
                        p(&["TargetName", "ComputerName", "CN", "IPAddress", "__ComputerName"]),
                        p(&["Count"]),
                        p(&["TimeoutSeconds"]),
                        p(&["Delay"]),
                        p(&["BufferSize", "Size", "Bytes", "BS"]),
                        sw(&["IPv4"]),
                        sw(&["IPv6"]),
                        sw(&["Quiet"]),
                        p(&["TcpPort"]),
                        sw(&["Ping"]),
                        sw(&["Repeat", "Continuous"]),
                        sw(&["Traceroute"]),
                        sw(&["MtuSize", "MtuSizeDetect"]),
                        p(&["MaxHops", "Ttl", "TimeToLive", "Hops"]),
                        p(&["Source"]),
                        sw(&["ResolveDestination"]),
                        sw(&["DontFragment"]),
                        sw(&["Detailed"]),
                    ],
                    &["TargetName"],
                );
                for unsupported in ["Repeat", "Traceroute", "MtuSize", "MaxHops", "Source", "ResolveDestination", "DontFragment", "Detailed"] {
                    if b.has(unsupported) {
                        self.problem(format!("Test-Connection -{unsupported}"));
                    }
                }
                let Some(target) = b.get("TargetName").cloned() else {
                    self.problem("Test-Connection without a host");
                    return Some(None);
                };
                let mut text = String::from("ping-host");
                for (key, flag) in [("Count", "--count"), ("TimeoutSeconds", "--timeout"), ("Delay", "--delay"), ("BufferSize", "--buffer"), ("TcpPort", "--tcp-port")] {
                    if let Some(value) = b.get(key).cloned() {
                        text.push_str(&format!(" {flag} {}", self.word(&value)));
                    }
                }
                for (key, flag) in [("IPv4", " --ipv4"), ("IPv6", " --ipv6"), ("Quiet", " --quiet")] {
                    if b.has(key) {
                        text.push_str(flag);
                    }
                }
                one(format!("{text} {}{}{redirects}", self.word(&target), quiet(&b)))
            }
            "convertto-html" => {
                let b = self.bind(
                    "ConvertTo-Html",
                    args,
                    &[
                        p(&["InputObject"]),
                        p(&["Property"]),
                        p(&["As"]),
                        sw(&["Fragment"]),
                        p(&["Title"]),
                        p(&["Head"]),
                        p(&["Body"]),
                        p(&["PreContent"]),
                        p(&["PostContent"]),
                        p(&["CssUri", "cu", "uri"]),
                        p(&["Charset"]),
                        p(&["Meta"]),
                        sw(&["Transitional"]),
                    ],
                    &["Property", "Head", "Title", "Body"],
                );
                let mut text = String::from("to-html");
                for (key, flag) in [("Fragment", " --fragment"), ("Transitional", " --transitional")] {
                    if b.has(key) {
                        text.push_str(flag);
                    }
                }
                match b.get("As").map(|a| literal_text(a).map(|t| t.to_lowercase())) {
                    None => {}
                    Some(Some(a)) if a == "table" => {}
                    Some(Some(a)) if a == "list" => text.push_str(" --list"),
                    _ => self.problem("ConvertTo-Html -As other than Table or List"),
                }
                if let Some(property) = b.get("Property").cloned() {
                    if !matches!(property, Expr::Array(_)) && literal_text(&property).is_none() {
                        self.problem("ConvertTo-Html -Property other than names");
                    }
                    text.push_str(&format!(" --property {}", self.text_word(&property)));
                }
                for (key, flag) in [("Title", "--title"), ("Head", "--head"), ("Body", "--body"), ("PreContent", "--pre"), ("PostContent", "--post"), ("CssUri", "--css"), ("Charset", "--charset"), ("Meta", "--meta")] {
                    if let Some(value) = b.get(key).cloned() {
                        text.push_str(&format!(" {flag} {}", self.word(&value)));
                    }
                }
                let input = b.get("InputObject").cloned().map(|i| format!("echo {} | ", self.word(&i))).unwrap_or_default();
                one(format!("{input}{text}{redirects}"))
            }
            "convertto-securestring" => {
                let b = self.bind("ConvertTo-SecureString", args, &[p(&["String"]), sw(&["AsPlainText"]), sw(&["Force"]), p(&["Key"]), p(&["SecureKey"])], &["String"]);
                for unsupported in ["Key", "SecureKey"] {
                    if b.has(unsupported) {
                        self.problem(format!("ConvertTo-SecureString -{unsupported}"));
                    }
                }
                let action = if b.has("AsPlainText") { "new" } else { "read" };
                let value = b.get("String").cloned().map(|v| format!(" {}", self.word(&v))).unwrap_or_default();
                one(format!("secure {action}{value}{}{redirects}", quiet(&b)))
            }
            "convertfrom-securestring" => {
                let b = self.bind("ConvertFrom-SecureString", args, &[p(&["SecureString"]), sw(&["AsPlainText"]), p(&["Key"]), p(&["SecureKey"])], &["SecureString"]);
                for unsupported in ["Key", "SecureKey"] {
                    if b.has(unsupported) {
                        self.problem(format!("ConvertFrom-SecureString -{unsupported}"));
                    }
                }
                let action = if b.has("AsPlainText") { "plain" } else { "save" };
                let value = b.get("SecureString").cloned().map(|v| format!(" {}", self.word(&v))).unwrap_or_default();
                one(format!("secure {action}{value}{}{redirects}", quiet(&b)))
            }
            "get-credential" => {
                let b = self.bind("Get-Credential", args, &[p(&["Credential", "UserName"]), p(&["Message"]), p(&["Title"])], &["Credential"]);
                let mut text = String::from("credential");
                if let Some(user) = b.get("Credential").cloned() {
                    if !matches!(user, Expr::Str { .. } | Expr::Bare(_)) {
                        self.problem("Get-Credential -Credential given a credential");
                        return Some(None);
                    }
                    text.push_str(&format!(" --user {}", self.word(&user)));
                }
                for (key, flag) in [("Message", "--message"), ("Title", "--title")] {
                    if let Some(value) = b.get(key).cloned() {
                        text.push_str(&format!(" {flag} {}", self.word(&value)));
                    }
                }
                one(format!("{text}{redirects}"))
            }
            "get-timezone" | "gtz" => {
                let b = self.bind("Get-TimeZone", args, &[p(&["Name"]), p(&["Id"]), sw(&["ListAvailable"])], &["Name"]);
                let mut text = String::from("timezone");
                if b.has("ListAvailable") {
                    text.push_str(" --list");
                }
                if let Some(id) = b.get("Id").cloned() {
                    text.push_str(&format!(" --id {}", self.text_word(&id)));
                }
                if let Some(name) = b.get("Name").cloned() {
                    text.push_str(&format!(" --name {}", self.text_word(&name)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "restart-computer" | "stop-computer" => {
                let restart = lower == "restart-computer";
                let cmdlet = if restart { "Restart-Computer" } else { "Stop-Computer" };
                let b = self.bind(
                    cmdlet,
                    args,
                    &[
                        p(&["ComputerName", "CN", "__SERVER", "Server", "IPAddress"]),
                        sw(&["Force"]),
                        sw(&["Wait"]),
                        p(&["For"]),
                        p(&["Timeout"]),
                        p(&["Delay"]),
                        p(&["Protocol"]),
                        p(&["WsmanAuthentication"]),
                        p(&["Credential"]),
                        p(&["DcomAuthentication", "Authentication"]),
                        p(&["Impersonation"]),
                        sw(&["AsJob"]),
                        p(&["ThrottleLimit"]),
                    ],
                    &["ComputerName"],
                );
                for unsupported in ["Wait", "For", "Timeout", "Delay", "Protocol", "WsmanAuthentication", "Credential", "DcomAuthentication", "Impersonation", "AsJob", "ThrottleLimit"] {
                    if b.has(unsupported) {
                        self.problem(format!("{cmdlet} -{unsupported}"));
                    }
                }
                if let Some(computer) = b.get("ComputerName").cloned()
                    && !literal_text(&computer).is_some_and(|c| matches!(c.to_lowercase().as_str(), "localhost" | "." | "127.0.0.1"))
                {
                    self.problem(format!("{cmdlet} of another computer"));
                    return Some(None);
                }
                // (Windows' shutdown; on Linux and macOS PowerShell runs `shutdown -r now` or `-P now` itself)
                let force = if b.has("Force") { " /f" } else { "" };
                let (windows, unix) = if restart { ("/r", "-r") } else { ("/s", "-P") };
                one(format!("if $os == \"windows\" {{ ^shutdown {windows} /t 0{force}{} }} else {{ ^shutdown {unix} now{} }}{redirects}", quiet(&b), quiet(&b)))
            }
            "get-psdrive" | "gdr" => {
                let b = self.bind("Get-PSDrive", args, &[p(&["Name"]), p(&["LiteralName"]), p(&["PSProvider"]), p(&["Scope"]), sw(&["UseTransaction"])], &["Name"]);
                let mut text = String::from("psdrive");
                if let Some(name) = b.get("Name").cloned() {
                    text.push_str(&format!(" --name {}", self.text_word(&name)));
                }
                if let Some(name) = b.get("LiteralName").cloned() {
                    if literal_text(&name).is_some_and(|n| crate::glob::is_pattern(&n)) {
                        self.problem("Get-PSDrive -LiteralName with wildcard characters");
                    }
                    text.push_str(&format!(" --name {}", self.word(&name)));
                }
                if let Some(provider) = b.get("PSProvider").cloned() {
                    text.push_str(&format!(" --provider {}", self.word(&provider)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "convertto-clixml" | "export-clixml" => {
                let export = lower == "export-clixml";
                let cmdlet = if export { "Export-Clixml" } else { "ConvertTo-CliXml" };
                let b = self.bind(cmdlet, args, &[p(&["Path"]), p(&["LiteralPath", "PSPath"]), p(&["InputObject"]), p(&["Depth"]), sw(&["Force"]), sw(&["NoClobber", "NoOverwrite"])], if export { &["Path"] } else { &["InputObject"] });
                let mut text = String::from("to-clixml");
                if export {
                    let Some(path) = b.get("Path").or_else(|| b.get("LiteralPath")).cloned() else {
                        self.problem("Export-Clixml without a path");
                        return Some(None);
                    };
                    text.push_str(&format!(" --path {}", self.word(&path)));
                    if b.has("NoClobber") {
                        text.push_str(" --no-clobber");
                    }
                }
                // (A list given is one object, as -InputObject takes it)
                if let Some(input) = b.get("InputObject").cloned() {
                    text.push_str(&format!(" --input {}", self.value_word(&input)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "convertfrom-clixml" | "import-clixml" => {
                let import = lower == "import-clixml";
                let cmdlet = if import { "Import-Clixml" } else { "ConvertFrom-CliXml" };
                let b = self.bind(cmdlet, args, &[p(&["Path"]), p(&["LiteralPath", "PSPath"]), p(&["InputObject"]), sw(&["IncludeTotalCount"]), p(&["First"]), p(&["Skip"])], if import { &["Path"] } else { &["InputObject"] });
                for unsupported in ["IncludeTotalCount", "First", "Skip"] {
                    if b.has(unsupported) {
                        self.problem(format!("{cmdlet} -{unsupported}"));
                    }
                }
                let mut text = String::from("from-clixml");
                if import {
                    let Some(path) = b.get("Path").or_else(|| b.get("LiteralPath")).cloned() else {
                        self.problem("Import-Clixml without a path");
                        return Some(None);
                    };
                    text.push_str(&format!(" --path {}", self.word(&path)));
                } else if let Some(input) = b.get("InputObject").cloned() {
                    text.push_str(&format!(" {}", self.word(&input)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            // (Only a variable's field changes as the list does: `$obj | Update-List -Property p`, written above)
            "update-list" => {
                self.problem("Update-List other than $object | Update-List -Property");
                Some(None)
            }
            "convertto-xml" => {
                let b = self.bind("ConvertTo-Xml", args, &[p(&["InputObject"]), p(&["As"]), p(&["Depth"]), sw(&["NoTypeInformation"])], &["InputObject"]);
                let mut text = String::from("to-xml");
                // (An XmlDocument, -As Document, is .NET's DOM, which Proxy Terminal hasn't)
                match b.get("As").map(|a| literal_text(a).map(|t| t.to_lowercase())) {
                    Some(Some(a)) if a == "string" => {}
                    Some(Some(a)) if a == "stream" => text.push_str(" --stream"),
                    _ => {
                        self.problem("ConvertTo-Xml -As other than String or Stream");
                        return Some(None);
                    }
                }
                if b.has("NoTypeInformation") {
                    text.push_str(" --no-types");
                }
                if let Some(depth) = b.get("Depth").cloned() {
                    text.push_str(&format!(" --depth {}", self.word(&depth)));
                }
                if let Some(input) = b.get("InputObject").cloned() {
                    text.push_str(&format!(" --input {}", self.value_word(&input)));
                }
                one(format!("{text}{redirects}"))
            }
            "set-date" => {
                let b = self.bind("Set-Date", args, &[p(&["Date"]), p(&["Adjust"]), p(&["DisplayHint"])], &["Date"]);
                // (Only the way the date is shown changes with -DisplayHint, which a date here hasn't)
                if b.get("DisplayHint").is_some_and(|h| !literal_text(h).is_some_and(|t| t.eq_ignore_ascii_case("DateTime"))) {
                    self.problem("Set-Date -DisplayHint other than DateTime");
                }
                let mut text = String::from("set-date");
                if let Some(adjust) = b.get("Adjust").cloned() {
                    text.push_str(&format!(" --adjust {}", self.value_word(&adjust)));
                }
                if let Some(date) = b.get("Date").cloned() {
                    text.push_str(&format!(" {}", self.word(&date)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            "send-mailmessage" => {
                let b = self.bind(
                    "Send-MailMessage",
                    args,
                    &[
                        p(&["To"]),
                        p(&["Subject", "sub"]),
                        p(&["Body"]),
                        p(&["SmtpServer", "ComputerName"]),
                        p(&["From"]),
                        p(&["Cc"]),
                        p(&["Bcc"]),
                        p(&["Attachments", "PsPath"]),
                        sw(&["BodyAsHtml", "BAH"]),
                        p(&["Credential"]),
                        p(&["DeliveryNotificationOption", "DNO"]),
                        p(&["Port"]),
                        p(&["Priority"]),
                        p(&["ReplyTo"]),
                        sw(&["UseSsl"]),
                        p(&["Encoding", "BE"]),
                    ],
                    &["To", "Subject", "Body", "SmtpServer"],
                );
                for unsupported in ["DeliveryNotificationOption", "ReplyTo"] {
                    if b.has(unsupported) {
                        self.problem(format!("Send-MailMessage -{unsupported}"));
                    }
                }
                let mut text = String::from("mail");
                for (key, flag) in [("From", "--from"), ("To", "--to"), ("Subject", "--subject"), ("Body", "--body"), ("Cc", "--cc"), ("Bcc", "--bcc"), ("Attachments", "--attach"), ("Priority", "--priority"), ("Port", "--port"), ("Credential", "--credential")] {
                    if let Some(value) = b.get(key).cloned() {
                        text.push_str(&format!(" {flag} {}", self.word(&value)));
                    }
                }
                // (Without -SmtpServer, $PSEmailServer's)
                match b.get("SmtpServer").cloned() {
                    Some(server) => text.push_str(&format!(" --server {}", self.word(&server))),
                    None => text.push_str(&format!(" --server ${}", self.var_name("PSEmailServer"))),
                }
                for (key, flag) in [("BodyAsHtml", " --html"), ("UseSsl", " --ssl")] {
                    if b.has(key) {
                        text.push_str(flag);
                    }
                }
                // (PowerShell warns that it's obsolete, on the output, as -File writes warnings)
                let warning = "print --warning \"The command 'Send-MailMessage' is obsolete. This cmdlet does not guarantee secure connections to SMTP servers. While there is no immediate replacement available in PowerShell, we recommend you do not use Send-MailMessage at this time. See https://aka.ms/SendMailMessage for more information.\"";
                one(format!("{warning}; {text}{}{redirects}", quiet(&b)))
            }
            "enable-netfirewallrule" | "disable-netfirewallrule" | "remove-netfirewallrule" | "set-netfirewallrule" => {
                let cmdlet = match lower {
                    "enable-netfirewallrule" => "Enable-NetFirewallRule",
                    "disable-netfirewallrule" => "Disable-NetFirewallRule",
                    "remove-netfirewallrule" => "Remove-NetFirewallRule",
                    _ => "Set-NetFirewallRule",
                };
                let b = self.bind(
                    cmdlet,
                    args,
                    &[
                        p(&["DisplayName"]),
                        p(&["Name", "ID"]),
                        p(&["DisplayGroup"]),
                        p(&["Group"]),
                        p(&["Enabled"]),
                        p(&["Action"]),
                        p(&["Protocol"]),
                        p(&["LocalPort"]),
                        p(&["RemotePort"]),
                        p(&["Profile"]),
                        p(&["Program"]),
                        p(&["Description"]),
                        p(&["NewDisplayName"]),
                        p(&["Direction"]),
                        p(&["PolicyStore"]),
                        p(&["InputObject"]),
                        sw(&["PassThru"]),
                        p(&["CimSession"]),
                        p(&["ThrottleLimit"]),
                        sw(&["AsJob"]),
                    ],
                    &["Name"],
                );
                // (netsh names a rule by its display name, and its group as -DisplayGroup does; a rule's -Name is an id
                // of Windows' own that netsh doesn't know)
                for unsupported in ["Name", "Group", "PolicyStore", "InputObject", "PassThru", "CimSession", "ThrottleLimit", "AsJob", "Direction"] {
                    if b.has(unsupported) {
                        self.problem(format!("{cmdlet} -{unsupported}"));
                    }
                }
                let setting_keys = ["Enabled", "Action", "Protocol", "LocalPort", "RemotePort", "Profile", "Program", "Description", "NewDisplayName"];
                if cmdlet != "Set-NetFirewallRule" {
                    for key in setting_keys {
                        if b.has(key) {
                            self.problem(format!("{cmdlet} -{key}"));
                        }
                    }
                }
                let setting = |s: &mut Self, key: &str, expr: Expr, lower_case: bool| -> String {
                    let value = match &expr {
                        Expr::Array(items) => Some(items.iter().map(|i| literal_text(i).unwrap_or_default()).collect::<Vec<_>>().join(",")),
                        other => literal_text(other),
                    };
                    match value {
                        Some(v) => quote(&format!("{key}={}", if lower_case { v.to_lowercase() } else { v })),
                        None => format!("(\"{key}=\" + (str {}))", s.expr(&expr).wrapped()),
                    }
                };
                let rule = match (b.get("DisplayName").cloned(), b.get("DisplayGroup").cloned()) {
                    (Some(name), _) => setting(self, "name", name, false),
                    (None, Some(group)) => setting(self, "group", group, false),
                    _ => {
                        self.problem(format!("{cmdlet} without -DisplayName or -DisplayGroup"));
                        return Some(None);
                    }
                };
                let mut words = vec!["advfirewall".to_string(), "firewall".into()];
                match cmdlet {
                    "Remove-NetFirewallRule" => {
                        words.push("delete".into());
                        words.push("rule".into());
                        words.push(rule);
                    }
                    _ => {
                        words.extend(["set".into(), "rule".into(), rule, "new".into()]);
                        match cmdlet {
                            "Enable-NetFirewallRule" => words.push("enable=yes".into()),
                            "Disable-NetFirewallRule" => words.push("enable=no".into()),
                            _ => {
                                let mut any = false;
                                if let Some(enabled) = b.get("Enabled").cloned() {
                                    any = true;
                                    match literal_text(&enabled).map(|e| e.to_lowercase()).or_else(|| self.switch_value(&enabled).map(|b| b.to_string())).as_deref() {
                                        Some("true") => words.push("enable=yes".into()),
                                        Some("false") => words.push("enable=no".into()),
                                        _ => self.problem("Set-NetFirewallRule -Enabled other than True or False"),
                                    }
                                }
                                for (key, name, lower_case) in [("NewDisplayName", "name", false), ("Action", "action", true), ("Protocol", "protocol", false), ("LocalPort", "localport", false), ("RemotePort", "remoteport", false), ("Profile", "profile", true), ("Program", "program", false), ("Description", "description", false)] {
                                    if let Some(value) = b.get(key).cloned() {
                                        any = true;
                                        let text = setting(self, name, value, lower_case);
                                        words.push(text);
                                    }
                                }
                                if !any {
                                    self.problem("Set-NetFirewallRule without a setting to change");
                                }
                            }
                        }
                    }
                }
                one(format!("netsh {}{}{redirects}", words.join(" "), quiet(&b)))
            }
            "test-netconnection" | "tnc" => {
                let b = self.bind(
                    "Test-NetConnection",
                    args,
                    &[p(&["ComputerName", "RemoteAddress", "cn"]), p(&["Port", "RemotePort"]), p(&["CommonTCPPort", "TCP"]), p(&["InformationLevel"]), sw(&["TraceRoute"]), p(&["Hops"]), p(&["ConstrainSourceAddress"]), p(&["ConstrainInterface"]), sw(&["DiagnoseRouting"])],
                    &["ComputerName"],
                );
                for unsupported in ["TraceRoute", "Hops", "ConstrainSourceAddress", "ConstrainInterface", "DiagnoseRouting"] {
                    if b.has(unsupported) {
                        self.problem(format!("Test-NetConnection -{unsupported}"));
                    }
                }
                // (Its object names the network's interface and route, which Proxy Terminal doesn't look up: only
                // -InformationLevel Quiet's yes or no is the same)
                if !b.get("InformationLevel").and_then(literal_text).is_some_and(|l| l.eq_ignore_ascii_case("Quiet")) {
                    self.problem("Test-NetConnection without -InformationLevel Quiet");
                    return Some(None);
                }
                let host = b.get("ComputerName").cloned().map(|h| self.word(&h)).unwrap_or_else(|| "internetbeacon.msedge.net".into());
                let port = match (b.get("Port").cloned(), b.get("CommonTCPPort").and_then(literal_text)) {
                    (Some(port), _) => Some(self.word(&port)),
                    (None, Some(common)) => match common.to_uppercase().as_str() {
                        "HTTP" => Some("80".into()),
                        "RDP" => Some("3389".into()),
                        "SMB" => Some("445".into()),
                        "WINRM" => Some("5985".into()),
                        other => {
                            self.problem(format!("Test-NetConnection -CommonTCPPort {other}"));
                            None
                        }
                    },
                    _ => None,
                };
                let text = match port {
                    Some(port) => format!("ping-host --tcp-port {port} {host}"),
                    None => format!("ping-host --quiet --count 1 {host}"),
                };
                one(format!("{text}{redirects}"))
            }
            "select-xml" => {
                let b = self.bind("Select-Xml", args, &[p(&["XPath"]), p(&["Xml", "Node"]), p(&["Path"]), p(&["LiteralPath", "PSPath", "LP"]), p(&["Content"]), p(&["Namespace"])], &["XPath", "Xml"]);
                // (An XmlDocument, [xml], is .NET's DOM, which the translation hasn't; text and files it reads)
                for unsupported in ["Xml", "Namespace"] {
                    if b.has(unsupported) {
                        self.problem(format!("Select-Xml -{unsupported}"));
                    }
                }
                let Some(xpath) = b.get("XPath").cloned() else {
                    self.problem("Select-Xml without -XPath");
                    return Some(None);
                };
                let mut text = format!("select-xml --xpath {}", self.word(&xpath));
                if let Some(paths) = self.path_or_literal(&b) {
                    text.push_str(&format!(" --path {paths}"));
                } else if let Some(content) = b.get("Content").cloned() {
                    text.push_str(&format!(" {}", self.word(&content)));
                }
                one(format!("{text}{}{redirects}", quiet(&b)))
            }
            _ => None,
        }
    }

    /// `$obj | Update-List -Property p -Add a -Remove r` (or -Replace): the list in the variable's field changed as
    /// .NET's ArrayList changes it.
    pub(super) fn update_list(&mut self, target: &Expr, args: &[Arg]) -> Option<String> {
        let b = self.bind("Update-List", args, &[p(&["Property"]), p(&["Add"]), p(&["Remove"]), p(&["Replace"]), p(&["InputObject"])], &["Property"]);
        if b.has("InputObject") {
            return None;
        }
        let path = self.target(target)?;
        let property = b.get("Property").and_then(literal_text)?;
        let mut text = String::from("update-list");
        for (key, flag) in [("Add", "--add"), ("Remove", "--remove"), ("Replace", "--replace")] {
            if let Some(value) = b.get(key).cloned() {
                text.push_str(&format!(" {flag} (list {})", self.word(&value)));
            }
        }
        let field = if property.chars().all(|c| c.is_alphanumeric() || c == '_') { format!(".{property}") } else { format!("[{}]", quote(&property)) };
        Some(format!("let {path}{field} = ({text} ${path}{field})"))
    }

    /// A word that is text, not a path: a bare pattern (`s*`) quoted, so it isn't matched against files.
    pub(super) fn text_word(&mut self, expr: &Expr) -> String {
        match (expr, literal_text(expr)) {
            (Expr::Bare(_), Some(text)) if crate::glob::is_pattern(&text) => quote(&text),
            _ => self.word(expr),
        }
    }

    /// Paths a cmdlet takes, a list of them as each one's word: bare (so `*` matches files) when `wildcards`.
    fn paths_word(&mut self, expr: &Expr, wildcards: bool) -> String {
        match expr {
            Expr::Array(items) => items.iter().map(|i| self.path_word(i, wildcards)).collect::<Vec<_>>().join(" "),
            other => self.path_word(other, wildcards),
        }
    }

    /// A cmdlet's -Path (its wildcards matching files) or -LiteralPath, as words.
    fn path_or_literal(&mut self, b: &Bound) -> Option<String> {
        match (b.get("Path").cloned(), b.get("LiteralPath").cloned()) {
            (Some(p), _) => Some(self.paths_word(&p, true)),
            (None, Some(p)) => Some(self.paths_word(&p, false)),
            _ => None,
        }
    }

    /// A variable cmdlet's -Scope: Some("Global") or Some("Script") (set in the outermost scope, as `$script:` is
    /// here), none for the local one.
    fn variable_scope(&mut self, cmdlet: &str, b: &Bound) -> Option<Option<&'static str>> {
        match b.get("Scope").map(|s| literal_text(s).map(|t| t.to_lowercase())) {
            None => Some(None),
            Some(Some(s)) if matches!(s.as_str(), "local" | "private" | "0") => Some(None),
            Some(Some(s)) if s == "global" => Some(Some("Global")),
            Some(Some(s)) if s == "script" => Some(Some("Script")),
            _ => {
                self.problem(format!("{cmdlet} -Scope other than Global, Script or Local"));
                None
            }
        }
    }
}
