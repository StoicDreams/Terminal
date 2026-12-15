# Proxy Terminal

A shell for Linux, macOS and Windows with a language people already know, built-in commands written in Rust (nothing
else to install), and a translator from PowerShell. It runs as a program of its own, `proxsh`, and as a library
for programs that run scripts.

The documentation, with examples of every feature, is on
[stoicdreams.com](https://www.stoicdreams.com/products/proxy-terminal).

```bash
cargo install proxsh
```

```proxsh
cd src && cargo build --release || print -c red "the build failed"
ls -R --filter *.rs | where { $it.size > 10000 } | sort --by size -r | each { $it.name }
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

## Running PowerShell scripts

`proxsh` runs PowerShell scripts without PowerShell by **translating** them into its own language, not by running
PowerShell. Most common scripts give the same output, but it is **not a one-to-one match**, so check a script with
`proxsh translate script.ps1` and compare its output with `pwsh` before relying on it. What to expect:

- **`pwsh` runs what can't be fully converted.** Before a script starts, `proxsh` checks that all of it, and the scripts
  it dot-sources, can be translated. When something can't, it prints each problem with its line and runs the whole script
  with `pwsh` instead. Without `pwsh` it says so, and runs the script only as far as it can: a statement that can't be
  translated stops it when it's reached, with exit code 1. `proxsh translate` names the problems without running anything.
- **Not translated:** PowerShell modules' own commands it hasn't got (Azure's `Az`, `Get-Counter`, remoting), classes
  with a constructor, `$this` or properties of their own,
  `Add-Type` and runspaces, .NET types and methods beyond the common ones, Pester commands beyond its own runner's, and
  arguments a cmdlet has no parameter for.
- **An uncaught exception ends the script** (a failed `[int]"abc"`, a .NET method that throws), with exit code 1, where
  PowerShell writes the error and goes on. A cmdlet's own non-terminating errors carry on, as in PowerShell. Error
  messages are one line with the file and line, not PowerShell's layout.
- **Unix-style names** (`ls`, `cat`, `rm`, `cp`, `mv`, `mkdir`, `sort`, `sleep`, `touch`) run Proxy Terminal's built-in
  commands on every computer, not the system's programs that PowerShell runs on Linux and macOS.
- **A hashtable keeps its keys in the order written**; PowerShell's order isn't predictable.
- **Output follows PowerShell's formats but not always exactly**: a too-wide table only shortens its last column.
- **Text is ordered in .NET's invariant culture** for English and common accented Latin letters; other alphabets by
  character code.
- **Some type names are shorter** (generic collections' `FullName`, CliXml's type names), and `[string[]]` doesn't turn
  items into text.
- **Relative paths given to .NET methods** (`[IO.File]::ReadAllText('a.txt')`) follow `Set-Location`, as cmdlets'
  do; PowerShell resolves them from the folder the process started in.
- **Regular expressions** use Proxy Terminal's own engine with .NET's syntax; a pattern that backtracks too long stops
  with an error.

A script should work in PowerShell first: never change a `.ps1` only so that it runs in `proxsh`.

Use `pwsh` when a script needs a PowerShell module, classes or wider .NET, or must match PowerShell exactly. The full
list, with how to choose, is on [stoicdreams.com](https://www.stoicdreams.com/products/proxy-terminal/powershell).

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
(or a test) can give it its own. [Rust Library](https://www.stoicdreams.com/products/proxy-terminal/library)
has more examples.

## Licence

MIT or Apache-2.0, at your choice. Copyright © Stoic Dreams.
