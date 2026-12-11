# Proxy Terminal

A shell for Linux, macOS and Windows with a language people already know, built-in commands written in Rust (nothing
else to install), and a translator from PowerShell. It runs as a program of its own, `proxsh`, and as a library, which
Task Proxy builds in to run PowerShell scripts where PowerShell isn't installed.

```proxsh
cd src && cargo build --release || print -c red "the build failed"
ls -R *.rs | where { $it.size > 10000 } | sort --by size -r | each { $it.name }
let version = (git describe --tags 2> /dev/null) || "none"
fn greet(who = "world", --loud) { if $loud { upper "Hello, $who" } else { "Hello, $who" } }
for project in (ls --dirs) { if exists (join-path $project.path Cargo.toml) { echo $project.name } }
```

## The program

```text
proxsh                      the prompt (line editing, history kept between sessions, Tab to complete)
                            (lines naming a password, token, API key or secret aren't kept in the history file)
proxsh FILE [ARGS...]       runs a script: .proxsh, or .ps1 translated from PowerShell
proxsh -c COMMAND [ARGS]    runs a line of Proxy Terminal
proxsh translate FILE       writes a PowerShell script in Proxy Terminal's language, marked to run as PowerShell does, or says what it can't translate
proxsh -NoProfile -File script.ps1 args    PowerShell's own way of running a script works too
```

## The library

```toml
[dependencies]
proxsh = "0.1"
```

```rust
use proxsh::{Config, Shell};

let mut shell = Shell::new(Config::this_process());
let code = shell.run_source("echo \"Hello from $os\"");

match proxsh::translate::powershell("Get-ChildItem -Directory | Select-Object -First 3") {
    // ls --dirs | first 3; translated.script() is the same marked `# proxsh: powershell`, to keep as a .proxsh file
    Ok(translated) => println!("{}", translated.text),
    Err(refused) => eprintln!("can't translate: {refused}"),
}
```

Everything the shell asks of the computer to run a program goes through `system::System`, so a program building it in
(or a test) can give it its own. The language, its built-in commands and the PowerShell the translator covers are
described in the project's [Task Proxy](https://www.taskproxy.com) pages (`.taskproxy/pages`).

## Licence

MIT or Apache-2.0, at your choice. Copyright © Stoic Dreams.
