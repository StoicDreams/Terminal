//! The built-in commands, written in Rust so they work the same on every computer with nothing installed.

mod checks;
mod data;
pub(crate) mod dotnet;
mod fs;
mod machine;
mod clixml;
mod xpath;
mod jobs;
mod portable;
mod zip;
mod records;
mod windows;
mod list;
mod sys;
mod text;

use crate::shell::{Flow, Out, Res, Shell, fail};

pub use jobs::Job;
use crate::value::Value;
use std::collections::HashMap;
use std::path::PathBuf;

/// A built-in command's call: its arguments and what was piped to it.
pub struct Call {
    pub name: String,
    pub args: Vec<Value>,
    /// Which arguments were written bare, so a leading `-` makes them a flag (quoted text and values never are)
    pub bare: Vec<bool>,
    pub input: Option<Vec<Value>>,
}

pub type BuiltinFn = fn(&mut Shell, Call, &mut Out) -> Res<()>;

pub struct Builtin {
    pub name: &'static str,
    pub usage: &'static str,
    pub about: &'static str,
    pub run: BuiltinFn,
}

macro_rules! commands {
    ($($name:literal, $usage:literal, $about:literal => $run:path;)*) => {
        /// Every built-in command.
        pub static COMMANDS: &[Builtin] = &[$(Builtin { name: $name, usage: $usage, about: $about, run: $run },)*];
    };
}

commands! {
    "cd", "cd [folder | - | ~]", "Changes the folder: home with none, the one before with -" => fs::cd;
    "pwd", "pwd [--ps]", "The folder (--ps as PowerShell's PathInfo, its Path shown as a table)" => fs::pwd;
    "pushd", "pushd folder", "Keeps the folder and changes to another" => fs::pushd;
    "popd", "popd", "Goes back to the folder pushd kept" => fs::popd;
    "ls", "ls [-a] [-l] [-R] [-d] [--depth n] [--dirs] [--files] [--hidden] [--filter pattern] [--name] [paths]", "Files and folders, as file values: -a with hidden ones (--hidden only those), -l in long form, -R in every folder below, -d folders named themselves rather than what they hold" => fs::ls;
    "cat", "cat [--lines] [--bytes] [--head n] [--tail n] [files]", "A file's text, or its lines (or bytes)" => fs::cat;
    "save", "save [-a] [-n] [-p] [--bytes] [--format] file [values]", "Writes the values (or the input) to a file as text (or bytes): -a adds to it, -n with no line end, --format as Out-File shows them" => fs::save;
    "cp", "cp [-r] [-f] [-n] from... to", "Copies files, and folders with -r; -n keeps one already there, failing" => fs::cp;
    "mv", "mv [-f] [-n] from... to", "Moves or renames files and folders; -n keeps one already there, failing" => fs::mv;
    "rm", "rm [-r] [-f] paths", "Deletes files, and folders with -r; -f says nothing of ones missing" => fs::rm;
    "mkdir", "mkdir [-p] [--passthru] folders", "Makes folders, with the ones above them; -p is fine with ones already there" => fs::mkdir;
    "touch", "touch [-p] [--passthru] files", "Makes empty files (with the folders above them, -p), or marks ones there as changed now" => fs::touch;
    "exists", "exists [--file] [--dir] paths", "Whether every path exists (as a file or folder): succeeds or fails, and outputs true or false" => fs::exists;
    "test", "test -e|-f|-d path", "Whether a path exists, is a file, or is a folder" => fs::test;
    "stat", "stat paths", "File values for paths" => fs::stat;
    "join-path", "join-path [--ps] parts...", "Parts of a path joined with the computer's separator (--ps as Join-Path joins them: \\ as / on Linux and macOS, failing on a drive the computer doesn't have)" => fs::join_path;
    "basename", "basename [--stem] [--ext] path", "A path's last part (without its extension with --stem; only its extension with --ext)" => fs::basename;
    "dirname", "dirname [--ps] path", "The folder a path is in (--ps as Split-Path gives it: \\ as / on Linux and macOS)" => fs::dirname;
    "realpath", "realpath paths", "Whole paths, from the folder; fails for one that doesn't exist" => fs::realpath;
    "tempdir", "tempdir [--new [prefix]]", "The folder for temporary files, or a new folder of its own in it" => fs::tempdir;
    "echo", "echo values", "Outputs the values" => text::echo;
    "print", "print [-c color] [-b color] [-n] [--warning] values", "Writes text to the terminal (not the output): -c its color, -b its background, -n no line end, --warning as PowerShell's warning" => text::print;
    "eprint", "eprint [-c color] values", "Writes text to the errors" => text::eprint;
    "format", "format template values", "Fills {0}, {1,8}, {2:N2} in the template with the values, as .NET does" => text::format;
    "lines", "lines", "Text split into its lines" => text::lines;
    "split", "split [-r] [--count n] separator [text]", "Text split at a separator (a regular expression with -r, its groups kept as parts), into at most n parts" => text::split;
    "format-table", "format-table [--list] [--property names] [--hide-headers] [values]", "The values (or the input) laid out as PowerShell's Format-Table (or with --list Format-List) shows them" => text::format_table;
    "out-string", "out-string [--stream] [--no-newline] [--width n] [values]", "The values (or the input) as the text they're shown as, each line ending with a line end (each line on its own with --stream), as PowerShell's Out-String gives it" => text::out_string;
    "join", "join [separator]", "The input joined into one text" => text::join;
    "trim", "trim [chars] [text]", "Text without spaces (or these characters) at either end" => text::trim;
    "trim-start", "trim-start [chars] [text]", "Text without spaces (or these characters) at its start" => text::trim_start;
    "trim-end", "trim-end [chars] [text]", "Text without spaces (or these characters) at its end" => text::trim_end;
    "upper", "upper [text]", "Text in capitals" => text::upper;
    "lower", "lower [text]", "Text in small letters" => text::lower;
    "replace", "replace [-r] [-i] [-t] [--count n] from to [text]", "Text with every from (or the first n) replaced (a regular expression with -r, $1 its groups unless -t takes to as written; -i ignoring case)" => text::replace;
    "html-encode", "html-encode [-d] [text]", "Text with & < > \" and ' written as HTML's entities, or read back with -d" => text::html_encode;
    "substr", "substr start [length] [text]", "Part of text, from a character" => text::substr;
    "len", "len [value]", "Text's characters, or a list's items" => text::len;
    "contains", "contains [-i] value [in]", "Whether text has the value in it, or a list has it" => text::contains;
    "starts-with", "starts-with [-i] start [text]", "Whether text starts with it" => text::starts_with;
    "ends-with", "ends-with [-i] end [text]", "Whether text ends with it" => text::ends_with;
    "index-of", "index-of [--last] [--from n] value [text | list]", "Where in text the value is first (or last) found, or which item of a list it is; -1 when it isn't" => text::index_of;
    "like", "like [-c] [--not] [--of value] pattern [text]", "Whether text matches a pattern with * and ?, ignoring case (-c minds it); --of a translated script's list gives its items that match (or don't, with --not)" => text::like;
    "regex-escape", "regex-escape [text]", "Text as a regular expression that matches it exactly" => text::regex_escape;
    "from-json", "from-json [text]", "Values read from JSON" => text::from_json;
    "to-json", "to-json [--compress] [--depth n] [value]", "A value as JSON; lists and maps more than --depth levels in (2 in a translated script, as ConvertTo-Json) as their text, with a warning" => text::to_json;
    "where", "where {block}", "The input items for which the block, with the item as $it, is true" => list::where_;
    "each", "each [--begin {block}] [--end {block}] {block}", "Runs the block for each input item, as $it, giving what it outputs (with blocks before and after)" => list::each;
    "entries", "entries [map]", "A map's entries: Key (or Name) and Value" => list::entries;
    "pick", "pick [--exclude names] [--index n] fields", "Each input item as a map of the fields named (or computed: {Name: n, Expression: {block}})" => list::pick;
    "sort", "sort [--by fields] [-r] [-u] [-i] [--case-sensitive] [--ordinal] [--keep-nulls]", "The input sorted, text ignoring case (in a translated PowerShell script, in the culture's order, small letters first with --case-sensitive; by fields, blocks or {Expression, Descending} maps; -r last first; -u once each, -i counting text that differs only in case as the same)" => list::sort;
    "unique", "unique [--adjacent [-i] [--as-string] [--on-type]]", "The input with each value once, in its order (--adjacent: only those the same as the one before left out, as Get-Unique does)" => list::unique;
    "first", "first [n] [--keep-nulls]", "The input's first item, or first n" => list::first;
    "last", "last [n] [--keep-nulls]", "The input's last item, or last n" => list::last;
    "skip", "skip n [--keep-nulls]", "The input after its first n items" => list::skip;
    "count", "count", "How many items the input has" => list::count;
    "sum", "sum [--by field]", "The input's numbers (or their fields) added up" => list::sum;
    "min", "min [--by field]", "The input's smallest" => list::min;
    "max", "max [--by field]", "The input's largest" => list::max;
    "reverse", "reverse", "The input last first" => list::reverse;
    "get", "get field", "A field of each input item" => list::get;
    "range", "range [--up | --down] from to", "The whole numbers from one to another (with --up or --down, none when they go the other way)" => list::range;
    "measure", "measure [--by field] [--sum] [--average] [--maximum] [--minimum]", "The input's count, and its numbers' (or fields') sum, average, minimum and maximum (only those named, when any are), as a map" => list::measure;
    "list", "list [--of type] [values]", "The input (or the values) as one list, even when there is one or none; --of the .NET collection it stands for" => list::list;
    "int", "int [--of type] [value]", "A value as a whole number (one a .NET type such as byte holds, with --of)" => list::int;
    "float", "float [value]", "A value as a number" => list::float;
    "str", "str [value]", "A value as text" => list::str_;
    "bool", "bool [value]", "Whether a value is true (not false, null, 0, empty text or an empty list)" => list::bool_;
    "round", "round [value] [digits]", "A number rounded (to digits after the point); piped numbers take the digits alone" => list::round;
    "math", "math floor|ceiling|abs|min|max|sqrt|pow|truncate|log|log10|exp|sign numbers", "Floor, ceiling, absolute, smallest, largest, square root, power and the like" => list::math;
    "ignore", "ignore", "Discards the input" => list::ignore;
    "env", "env", "The environment, a NAME=value line each" => sys::env;
    "which", "which [--info] [--program] names", "Where each program is (or that it's a built-in command or function); fails for one not found. --info gives objects as Get-Command does, --program looks only for programs" => sys::which;
    "run", "run command|{block} [args]", "Runs a block, script or command named by a value" => sys::run;
    "run-own", "run-own script [args]", "Runs a script as a process of its own runs it (pwsh -File): an error that ends it is said where errors go and gives exit code 1, and what ran it goes on" => sys::run_own;
    "source", "source file|{block} [args]", "Runs a script or block in this scope, so its variables and functions stay" => sys::source;
    "set", "set [-e | +e | stop-on-error | +stop-on-error]", "Stop at any failing command (-e), at failing built-in commands (stop-on-error), or neither; with none, the variables" => sys::set;
    "sleep", "sleep seconds", "Waits" => sys::sleep;
    "date", "date [-u] [--format text] [--parse text] [--unix]", "The time now (or a date read from text) as a date, local (UTC with -u); --format writes it, as .NET's yyyy-MM-dd or strftime's %Y-%m-%d" => data::date;
    "date-add", "date-add [--years n] [--months n] [--days n] [--hours n] [--minutes n] [--seconds n] [--ms n] [date]", "A date moved on, or back with negative numbers" => data::date_add;
    "date-set", "date-set [--year n] [--month n] [--day n] [--hour n] [--minute n] [--second n] [--ms n] [date]", "A date with parts of its local time changed" => data::date_set;
    "span", "span [--days n] [--hours n] [--minutes n] [--seconds n] [--ms n] [text]", "A length of time, from its parts or text such as 01:30:00" => data::span;
    "version", "version [text]", "A version, such as 1.2.3, which compares number by number" => data::version;
    "regex-match", "regex-match [-a] [-i] pattern [text]", "The first match of a regular expression (every match with -a), with its Success, Value, Index and Groups" => data::regex_match;
    "match-lines", "match-lines [-a] [-c] [-s] [-v] [-q] [--show] [--first] patterns [--path files] [text]", "The lines matching a pattern, ignoring case unless -c (-s as written, -v not matching, -q whether any did, --show as text)" => data::match_lines;
    "guid", "guid [--format N|D|B|P] [--v7]", "A new random GUID (ordered by time with --v7)" => data::guid;
    "random", "random [--min n] [--max n] [--count n] [--secure]", "A random whole number from min up to max, or count of the input's items picked at random (from the operating system's randomness, for secrets, with --secure)" => data::random;
    "hash", "hash [-a sha256|sha512|sha384|sha1|md5] [--key bytes] [--file] [--bytes] [values]", "A hash of text or bytes in hex (keyed, HMAC, with --key), or of files with --file" => data::hash;
    "base64", "base64 [-d] [--bytes] [value]", "Text or bytes as Base64, or Base64 back with -d" => data::base64;
    "bytes", "bytes [-d] [--encoding utf8|ascii|unicode] [--int32 | --int64] [value]", "Text (or a whole number) as its bytes, or bytes back with -d" => data::bytes;
    "url-encode", "url-encode [text]", "Text with all but letters, digits and -_.~ as %XX" => data::url_encode;
    "url-decode", "url-decode [text]", "Text with %XX and + read back" => data::url_decode;
    "ps", "ps [--id n] [--name pattern]", "The running processes: Id, ProcessName, Path, CommandLine and Parent" => machine::ps;
    "kill", "kill [-signal | -s signal] ids", "Stops processes at once (ids, or processes from ps), or sends them a signal (-TERM, -9); -- -id is a process group" => machine::kill;
    "wait-pid", "wait-pid [--timeout secs] ids", "Waits for processes to end" => machine::wait_pid;
    "start", "start [--wait] [--window] [--no-shell] [--capture] [--dir folder] [--out file] [--err file] [--in file] [--passthru] [--info map] [--env map] program [args]", "Starts a program without waiting for it (or opens a web address or document, unless --no-shell); --capture keeps its output for proc-output, --env gives its whole environment" => machine::start;
    "proc-exit", "proc-exit process", "A started program's exit code once it has ended" => machine::proc_exit;
    "proc-exited", "proc-exited process", "Whether a process has ended" => machine::proc_exited;
    "proc-output", "proc-output [--errors] process", "What a program started with start --capture wrote" => machine::proc_output;
    "task-result", "task-result value", "A task's result: a started program's output once it has ended" => machine::task_result;
    "proc-affinity", "proc-affinity [--set mask] [process]", "The processors a process may run on, as a mask, or keeps it to them" => machine::proc_affinity;
    "registry", "registry get [--all] path [name] | set [--type t] path name value | remove path name", "Windows' registry: a value, all of a key's, or one set or removed" => windows::registry;
    "win-events", "win-events [--log names] [--filter map] [--max n]", "Windows' event log entries, newest first" => windows::win_events;
    "shortcut", "shortcut link", "Saves a Windows shortcut from its map (ShortcutPath, TargetPath, Arguments, WorkingDirectory, IconLocation)" => windows::shortcut;
    "free-port", "free-port", "A TCP port no program here listens on" => machine::free_port;
    "title-case", "title-case [text]", "Text with each word's first letter a capital, the rest small (words all in capitals kept)" => machine::title_case;
    "ports", "ports [--port n]", "The TCP ports listened on: LocalAddress, LocalPort and OwningProcess" => machine::ports;
    "ip-addresses", "ip-addresses", "The computer's network addresses: Address, AddressFamily, Interface, Loopback and Up" => machine::ip_addresses;
    "clip", "clip [--get] [-a] [values]", "Puts text on the clipboard, or with --get gives the clipboard's text" => machine::clip;
    "fetch", "fetch [-o file] [-X method] [-H header ...] [-d body] [--json] [--rest] [--full] [--skip-http-error-check] [--max-redirects n] url", "A web request (through curl): the response's text, JSON read with --json (or when it is JSON, --rest), or saved with -o" => machine::fetch;
    "read-line", "read-line [--secret] [prompt]", "A line typed in (not shown with --secret)" => machine::read_line;
    "tempfile", "tempfile [--ext .txt]", "Makes an empty file of its own in the temporary folder and gives its path" => machine::tempfile;
    "var-set", "var-set name [keys...] =|+= value", "Sets a variable where it is, or its part the keys name (or adds to it), changing a list or map in place, as a .NET collection's Add does" => data::var_set;
    "var-shift", "var-shift name", "Takes the first item of the list in a variable, and outputs it" => data::var_shift;
    "var-pop", "var-pop name", "Takes the last item of the list in a variable, and outputs it" => data::var_pop;
    "var-add-unique", "var-add-unique [-i] name value", "Adds a value to the list in a variable unless it's there, outputting whether it was added" => data::var_add_unique;
    "var-remove", "var-remove [-a] [-i] name value", "Takes a value's first copy (every one with -a) from the list in a variable, outputting whether one was there" => data::var_remove;
    "clear", "clear", "Clears the terminal" => sys::clear;
    "splat", "splat value", "A map's entries as -name value words (true ones as -name alone, false ones left out), or a list's items, as PowerShell's @name" => sys::splat;
    "transcript", "transcript start [-a] file | stop", "Keeps everything the shell writes in a file, until stopped" => sys::transcript;
    "net-interfaces", "net-interfaces", "The computer's network interfaces, as .NET's NetworkInterface: Name, OperationalStatus, NetworkInterfaceType and UnicastAddresses" => machine::net_interfaces;
    "is-type", "is-type value type", "Whether a value is of a PowerShell type: string, int, double, bool, array, hashtable, datetime ..." => data::is_type;
    "type-name", "type-name [--full] value", "The .NET type a PowerShell value would be: String, Int32, Object[], Hashtable ..." => data::type_name;
    "bits", "bits and|or|xor|shl|shr|not a [b]", "Whole numbers' bits" => data::bits;
    "dotnet-call", "dotnet-call Type.Method argc command [args]", "A .NET method a translated script calls, mapped to a command: checked first and failing as .NET throws" => dotnet::dotnet;
    "dotnet-string", "dotnet-string method text [args]", "Text's .NET method (Substring, Remove, Insert, IndexOf, LastIndexOf, PadLeft, PadRight, Replace), failing as .NET throws" => dotnet::dotnet_string;
    "dotnet-check", "dotnet-check Type.Method argc [args]", "A .NET method's arguments checked as .NET checks them, failing as it throws" => dotnet::dotnet_check;
    "dotnet-target", "dotnet-target [--check] [--method NAME] value", "The value a .NET method is called on, failing when it's null, as PowerShell's call on $null does (and with --method, a string's method on an empty list); --check puts nothing out" => dotnet::dotnet_target;
    "dotnet-inner", "dotnet-inner text", "An error's own reason: a .NET method's exception without PowerShell's `Exception calling` around it, as a trap's $_ gives" => dotnet::dotnet_inner;
    "param-check", "param-check name given value [--mandatory kind] [--allow kinds] [--set list] [--range limits] [--length limits] [--count limits] [--pattern regex] [--script {block}] [--not null|empty|blank] [--message text]", "Fails when a translated script's parameter was given a value it doesn't take, as [ValidateSet()] and the like do" => checks::param_check;
    "stopwatch", "stopwatch new [--start] | start | stop | restart | reset | elapsed | ms | running stopwatch", ".NET's Stopwatch: made (started), started and stopped where it's held, its time read as it is now" => dotnet::stopwatch;
    "dotnet-list", "dotnet-list method collection [args]", "A .NET collection's method (Peek, RemoveAt, Insert, a dictionary's Add), changing it where it is and failing as .NET throws" => dotnet::dotnet_list;
    "clone", "clone [--to-array] [--names names] [value]", "A list's or map's copy: a new one holding the same items, as .NET's Clone gives (--to-array: an array of them, as a collection's ToArray gives; --names: a map's keys written as these names are)" => data::clone;
    "ref-make", "ref-make name", "A reference to a variable, by its name" => data::ref_make;
    "ref-get", "ref-get ref", "The value of the variable a reference names" => data::ref_get;
    "ref-set", "ref-set ref value", "Sets the variable a reference names" => data::ref_set;
    "is-admin", "is-admin", "Whether this runs as an administrator (root on Linux and macOS)" => sys::is_admin;
    "file-mode", "file-mode path mode", "Sets a file's permissions on Linux and macOS, from .NET's UnixFileMode names (UserRead, UserWrite, UserExecute ...) or chmod's number (755)" => fs::file_mode;
    "link", "link [--hard] [-f] target path", "Makes a link to the target (symbolic unless --hard)" => fs::link;
    "group", "group [--by fields] [--no-element] [--case-sensitive]", "The input grouped by fields (or blocks): Count, Name and Group" => records::group;
    "members", "members [value]", "A value's fields: Name, MemberType and Definition" => records::members;
    "from-csv", "from-csv [-d delimiter] [--header names] [--path file] [text]", "CSV read as records, by its header's names" => records::from_csv;
    "to-csv", "to-csv [-d delimiter] [--no-header] [--path file] [-a]", "Records as CSV, or written to a file" => records::to_csv;
    "object", "object [map]", "A map made an object (a record), as [pscustomobject] makes one" => records::object;
    "ordered", "ordered [map]", "A map made an ordered dictionary, as PowerShell's [ordered]@{} makes one" => records::ordered;
    "map-of", "map-of key value ...", "A map of keys made as the script runs" => records::map_of;
    "with-stop", "with-stop {block}", "Runs a block stopping at its first failing command, as -ErrorAction Stop does" => sys::with_stop;
    "error", "error message", "Fails with the message, as Write-Error does (stopping the script under set stop-on-error)" => sys::error;
    "cpu-count", "cpu-count", "How many processors the computer has" => sys::cpu_count;
    "host-name", "host-name", "The computer's name" => sys::host_name;
    "env-var", "env-var [--set] [--remove] [--target Process|User|Machine] name [value]", "An environment variable of this process, or the user's or computer's kept ones (Windows)" => sys::env_var;
    "ps-modules", "ps-modules [--loaded] [names]", "PowerShell's modules installed on this computer: Name, Version and Path" => sys::ps_modules;
    "ps-block", "ps-block text", "PowerShell's text translated as a block" => sys::ps_block;
    "full-path", "full-path [--is-rooted] [--is-qualified] [--root] [--from folder] path", "A path made whole and tidied, whether or not it exists" => fs::full_path;
    "relative-path", "relative-path from to", "The path from a folder to another path" => fs::relative_path;
    "special-folder", "special-folder name", "A folder by .NET's SpecialFolder name: Desktop, MyDocuments, ApplicationData ..." => fs::special_folder;
    "chars", "chars [text]", "Text's characters, each as text" => text::chars;
    "char", "char [--code] number", "The character a number is (or with --code a character's number)" => text::char_;
    "help", "help [command]", "The built-in commands, or how to use one" => sys::help;
    "history", "history", "The lines typed at the prompt" => sys::history;
    "ps-var", "ps-var get|set|new|clear [--scope Global|Script|Local] [--value-only] [--passthru] [--force] names [value]", "PowerShell's variables by name: Get-, Set-, New- and Clear-Variable" => portable::ps_var;
    "tee", "tee [-a] [--var name] [file]", "Passes the input on, keeping it in a file or a variable too" => portable::tee;
    "compare", "compare [--include-equal] [--exclude-different] [--passthru] [-c] [--sync n] [--property names] reference [difference]", "What's in one list and not the other, with SideIndicator <= or => (== for both), as Compare-Object says it" => portable::compare;
    "from-string-data", "from-string-data [-d delimiter] [texts]", "Text's name = value lines as a hashtable" => portable::from_string_data;
    "test-json", "test-json [--path] [text]", "Whether text (or a file's) is JSON" => portable::test_json;
    "uptime", "uptime [--since]", "How long the computer has been on (or since when)" => portable::uptime;
    "truncate", "truncate paths", "Empties files" => portable::truncate;
    "unblock", "unblock paths", "Marks downloaded files as safe to open (Windows' Zone.Identifier, macOS's quarantine)" => portable::unblock;
    "verbs", "verbs [--verb patterns] [--group names]", "PowerShell's approved verbs" => portable::verbs;
    "from-psd1", "from-psd1 [--path file] [--localized --dir folder --file name --culture name] [text]", "A PowerShell data file's hashtable, nothing in it run" => portable::from_psd1;
    "ps-alias", "ps-alias get|set|new|remove|export|import [--definition patterns] [--exclude patterns] [--option o] [--passthru] [--force] [--as-script] [-a] [--name patterns] [names] [value]", "PowerShell's aliases: Get-, Set-, New-, Remove-, Export- and Import-Alias" => portable::ps_alias;
    "ps-host", "ps-host [--title text] [--read-key]", "PowerShell's host, as Get-Host and $Host give it; --title sets the window's title, --read-key waits for a key" => portable::ps_host;
    "hex", "hex [--path] [-e encoding] [--count n] [--offset n] [values]", "Values' (or files') bytes in rows of 16, as Format-Hex shows them" => portable::hex;
    "zip", "zip [--update] [--force] [--store] [--passthru] archive paths", "Files and folders (or those piped) put in a zip archive" => portable::zip;
    "unzip", "unzip [--force] [--passthru] archive [folder]", "A zip archive's files written out in a folder" => portable::unzip;
    "job", "job start|get|wait|receive|stop|remove [--thread] [--name n] [--dir folder] [--using map] [--args list] [--id ids] [--state s] [--timeout secs] [--any] [--wait] [--keep] [--auto-remove] [--force] [script | jobs]", "Background jobs: a script run on a thread of its own, its output kept until received" => jobs::job;
    "ping-host", "ping-host [--count n] [--timeout secs] [--delay secs] [--buffer n] [--ipv4] [--ipv6] [--quiet] [--tcp-port n] hosts", "Pings hosts (or tries a TCP port on them), as Test-Connection does" => portable::ping_host;
    "to-html", "to-html [--fragment] [--list] [--property names] [--title t] [--head lines] [--body lines] [--pre lines] [--post lines] [--css uri] [--charset c] [--meta map] [--transitional]", "The input as an HTML table or list, a line each" => portable::to_html;
    "secure", "secure new|read|plain|save [values]", "SecureStrings: made from text or from saved text, and their text or saved text" => portable::secure;
    "credential", "credential [--user name] [--message m] [--title t] | --network credential", "A user name and password typed in, as Get-Credential asks for one" => portable::credential;
    "timezone", "timezone [--id ids] [--name patterns] [--list]", "The computer's time zone (or those named), as Get-TimeZone gives it" => portable::timezone;
    "psdrive", "psdrive [--name patterns] [--provider name] [names]", "PowerShell's drives, with how full each disk is" => portable::psdrive;
    "to-clixml", "to-clixml [--path file] [--no-clobber] [--input value] [values]", "Values as PowerShell's CLIXML, or written to a file" => portable::to_clixml;
    "from-clixml", "from-clixml [--path] [texts]", "The values PowerShell's CLIXML (or a file of it) holds" => portable::from_clixml;
    "update-list", "update-list [--add list] [--remove list] [--replace list] list", "A list with items added, removed (each once) or replaced" => portable::update_list;
    "to-xml", "to-xml [--stream] [--no-types] [--depth n] [--input value] [values]", "Values as XML, as ConvertTo-Xml writes them" => portable::to_xml;
    "set-date", "set-date [--adjust span] [date]", "Sets the computer's clock (an administrator's to set)" => portable::set_date;
    "mail", "mail --from address --to addresses [--subject s] [--body text] [--html] [--cc addresses] [--bcc addresses] [--attach files] [--priority p] [--server host] [--port n] [--ssl] [--credential map]", "Sends an email through an SMTP server (by curl)" => portable::mail;
    "select-xml", "select-xml --xpath path [--path] [texts or files]", "What an XPath finds in XML (or XML files): Node, Path and Pattern" => portable::select_xml;
    "true", "true", "Succeeds" => sys::true_;
    "false", "false", "Fails, saying nothing" => sys::false_;
}

/// Every built-in command: the shell's own, and the Pester runner's when it's built in.
pub fn all() -> impl Iterator<Item = &'static Builtin> {
    let pester: &'static [Builtin] = {
        #[cfg(feature = "pester")]
        {
            crate::pester::COMMANDS
        }
        #[cfg(not(feature = "pester"))]
        {
            &[]
        }
    };
    COMMANDS.iter().chain(pester)
}

pub fn find(name: &str) -> Option<BuiltinFn> {
    // (By a map made once: every command a script runs is looked up here)
    static BY_NAME: std::sync::OnceLock<HashMap<&'static str, BuiltinFn>> = std::sync::OnceLock::new();
    BY_NAME.get_or_init(|| {
        let mut map = HashMap::new();
        for command in all() {
            map.entry(command.name).or_insert(command.run);
        }
        map
    })
    .get(name)
    .copied()
}

pub fn usage(name: &str) -> Option<String> {
    all().find(|c| c.name == name).map(|c| format!("{}\n  {}\n", c.usage, c.about))
}

/// Runs a built-in command, or says how to use it when its arguments ask with --help.
pub fn invoke(shell: &mut Shell, run: BuiltinFn, call: Call, out: &mut Out) -> Res<()> {
    // (Only --help written bare: quoted, or from a variable, it's a value the command takes, as `save f '--help'`)
    let asked = call.args.iter().enumerate().any(|(i, a)| matches!(a, Value::Str(s) if s == "--help") && call.bare.get(i).copied().unwrap_or(true));
    if asked && !matches!(call.name.as_str(), "echo" | "run") {
        shell.write_out(&usage(&call.name).unwrap_or_default());
        return Ok(());
    }
    run(shell, call, out)
}

/// A command's flags and the rest of its arguments.
pub struct Args {
    flags: HashMap<&'static str, Value>,
    pub rest: Vec<Value>,
}

impl Args {
    /// Reads flags named in `spec` ("r|recurse" for -r and --recurse, a trailing "=" when it takes a value, "=*" when
    /// each time it's given adds a value, as curl's -H) from the arguments. `--` ends the flags; a `-` word that isn't one is a failure, unless it's a number.
    pub fn parse(name: &str, args: Vec<Value>, bare: &[bool], spec: &[&'static str]) -> Res<Args> {
        Self::parse_with(name, args, bare, spec, false)
    }

    /// As `parse`, the flags ending at the first argument that isn't one: what follows is a program's own words, as
    /// `start program --version` gives `--version` to the program.
    pub fn parse_leading(name: &str, args: Vec<Value>, bare: &[bool], spec: &[&'static str]) -> Res<Args> {
        Self::parse_with(name, args, bare, spec, true)
    }

    fn parse_with(name: &str, args: Vec<Value>, bare: &[bool], spec: &[&'static str], leading: bool) -> Res<Args> {
        let lookup = |flag: &str| -> Option<(&'static str, bool)> {
            spec.iter().find_map(|entry| {
                let (names, takes) = match entry.strip_suffix("=*").or_else(|| entry.strip_suffix('=')) {
                    Some(names) => (names, true),
                    None => (*entry, false),
                };
                names.split('|').any(|n| n == flag).then(|| (names.split('|').find(|n| n.len() > 1).unwrap_or(names), takes))
            })
        };
        let many: Vec<&str> = spec.iter().filter_map(|e| e.strip_suffix("=*")).filter_map(|n| n.split('|').find(|n| n.len() > 1)).collect();
        let mut flags: HashMap<&'static str, Value> = HashMap::new();
        // (A value for a flag given before, which keeps them all when it takes many)
        let give = |flags: &mut HashMap<&'static str, Value>, key: &'static str, value: Value| match flags.remove(key) {
            Some(before) if many.contains(&key) => {
                let mut all = before.into_items();
                all.extend(value.into_items());
                flags.insert(key, Value::list(all));
            }
            _ => {
                flags.insert(key, value);
            }
        };
        let mut rest = Vec::new();
        let mut args = args.into_iter().enumerate();
        let mut only_rest = false;
        while let Some((i, arg)) = args.next() {
            let Value::Str(text) = &arg else {
                only_rest |= leading;
                rest.push(arg);
                continue;
            };
            if !bare.get(i).copied().unwrap_or(true) {
                only_rest |= leading;
                rest.push(arg);
                continue;
            }
            if only_rest || text == "-" || !text.starts_with('-') || crate::value::parse_number(text).is_some() {
                only_rest |= leading;
                rest.push(arg);
                continue;
            }
            if text == "--" {
                only_rest = true;
                continue;
            }
            if let Some(long) = text.strip_prefix("--") {
                let (flag, given) = match long.split_once('=') {
                    Some((f, v)) => (f, Some(v.to_string())),
                    None => (long, None),
                };
                let Some((key, takes)) = lookup(flag) else {
                    return fail(format!("{name}: no flag --{flag} (see {name} --help)"));
                };
                let value = if takes {
                    match given.map(Value::Str).or_else(|| args.next().map(|(_, v)| v)) {
                        Some(v) => v,
                        None => return fail(format!("{name}: --{flag} needs a value")),
                    }
                } else {
                    // (--flag=false turns a flag off, as a switch set by a value is)
                    Value::Bool(!given.is_some_and(|g| matches!(g.to_lowercase().as_str(), "false" | "0" | "no" | "")))
                };
                give(&mut flags, key, value);
                continue;
            }
            let letters: Vec<char> = text[1..].chars().collect();
            let mut i = 0;
            while i < letters.len() {
                let letter = letters[i].to_string();
                let Some((key, takes)) = lookup(&letter) else {
                    return fail(format!("{name}: no flag -{letter} (see {name} --help)"));
                };
                if takes {
                    let attached: String = letters[i + 1..].iter().collect();
                    let value = if attached.is_empty() { args.next().map(|(_, v)| v) } else { Some(Value::Str(attached)) };
                    match value {
                        Some(v) => give(&mut flags, key, v),
                        None => return fail(format!("{name}: -{letter} needs a value")),
                    };
                    break;
                }
                flags.insert(key, Value::Bool(true));
                i += 1;
            }
        }
        Ok(Args { flags, rest })
    }

    /// The arguments that aren't flags, taken.
    pub fn take_rest(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.rest)
    }

    pub fn has(&self, key: &str) -> bool {
        self.flags.get(key).is_some_and(Value::truthy)
    }

    pub fn value(&self, key: &str) -> Option<&Value> {
        self.flags.get(key)
    }

    pub fn text(&self, key: &str) -> Option<String> {
        self.flags.get(key).map(Value::to_text)
    }

    pub fn number(&self, name: &str, key: &str) -> Res<Option<i64>> {
        match self.flags.get(key) {
            None => Ok(None),
            Some(value) => match value.as_int() {
                Some(n) => Ok(Some(n)),
                None => fail(format!("{name}: --{key} needs a number, not '{}'", value.to_text())),
            },
        }
    }
}

/// The values a command works on: its input when piped one, else its arguments.
pub fn subjects(input: Option<Vec<Value>>, rest: Vec<Value>) -> Vec<Value> {
    match input {
        Some(items) if rest.is_empty() => items,
        _ => rest.into_iter().flat_map(Value::into_items).collect(),
    }
}

/// A path from a value: a file's own, or text from the shell's folder.
/// In a translated script, a null path given fails as PowerShell refuses binding it ("Cannot bind argument to
/// parameter 'Path' because it is null."), where it was left out, as a list's nothing is, and the command ran as if
/// given none (2026-12-11: `Set-Content -Path $null` wrote to the folder the script was in).
pub fn no_null_path(values: &[Value]) -> Res<()> {
    if crate::value::powershell_text() && values.iter().any(|v| matches!(v, Value::Null)) {
        return Err(Flow::Error("Cannot bind argument to parameter 'Path' because it is null.".into()));
    }
    Ok(())
}

pub fn path_of(shell: &Shell, value: &Value) -> Res<PathBuf> {
    match value {
        Value::File(file) => Ok(file.path.clone()),
        // (A translated script's null or empty path is refused as PowerShell refuses binding it)
        Value::Null if crate::value::powershell_text() => Err(Flow::Error("Cannot bind argument to parameter 'Path' because it is null.".into())),
        Value::Str(text) if text.is_empty() && crate::value::powershell_text() => Err(Flow::Error("Cannot bind argument to parameter 'Path' because it is an empty string.".into())),
        other => {
            let text = other.to_text();
            if let Some(drive) = shell.missing_drive(&text) {
                return Err(Flow::Fail(format!("Cannot find drive. A drive with the name '{drive}' does not exist.")));
            }
            Ok(shell.path(&text))
        }
    }
}

thread_local! {
    static REGEXES: std::cell::RefCell<HashMap<String, crate::regex::Regex>> = std::cell::RefCell::new(HashMap::new());
}

/// A regular expression, kept once made.
pub fn regex(pattern: &str) -> Result<crate::regex::Regex, String> {
    if let Some(found) = REGEXES.with(|r| r.borrow().get(pattern).cloned()) {
        return Ok(found);
    }
    // (A translated script's pattern .NET can't read fails as PowerShell's does, which stops it where a catch takes it)
    let made = crate::regex::Regex::new(pattern).map_err(|e| {
        if crate::value::powershell_text() { e.dotnet_message(pattern) } else { format!("'{pattern}' isn't a regular expression it can read: {e}") }
    })?;
    REGEXES.with(|r| {
        let mut regexes = r.borrow_mut();
        if regexes.len() > 256 {
            regexes.clear();
        }
        regexes.insert(pattern.to_string(), made.clone());
    });
    Ok(made)
}

/// A regular expression made from a pattern the command changed (`(?i)` added, or escaped), its failure naming the
/// pattern as it was written.
pub fn regex_as(written: &str, pattern: &str) -> Result<crate::regex::Regex, String> {
    regex(pattern).map_err(|e| match crate::value::powershell_text() {
        // (.NET's message is of the pattern as written, where in it, not of the one made from it)
        true => regex(written).err().unwrap_or(e),
        false => e.replacen(&format!("'{pattern}'"), &format!("'{written}'"), 1),
    })
}

/// Text without the terminal's color codes (`ESC [ ... m`).
pub fn strip_colors(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for d in chars.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// A value that couldn't be converted: in a script translated from PowerShell it stops the script (a catch can take
/// it), as a failed cast does there; elsewhere a command's failure, as any.
pub fn failed_conversion<T>(name: &str, message: impl std::fmt::Display) -> Res<T> {
    if crate::value::powershell_text() {
        return Err(Flow::Error(format!("{name}: {message}")));
    }
    failed(name, message)
}

/// A cast that fails: in a translated script, as PowerShell's does, `Cannot convert value "x" to type "T". Error:
/// "reason"`, which stops the script where a catch takes it; else as `failed_conversion` says `plain`.
pub fn failed_cast<T>(name: &str, value: &Value, type_name: &str, reason: &str, plain: impl std::fmt::Display) -> Res<T> {
    if crate::value::powershell_text() {
        return Err(Flow::Error(format!("Cannot convert value \"{}\" to type \"{type_name}\". Error: \"{reason}\"", value.to_text())));
    }
    failed_conversion(name, plain)
}

/// A path that isn't there: `name: written: what`, or in a translated script PowerShell's `Cannot find path 'full'
/// because it does not exist.`
pub fn no_path<T>(name: &str, path: &std::path::Path, written: &str, what: &str) -> Res<T> {
    if crate::value::powershell_text() {
        return Err(Flow::Fail(format!("Cannot find path '{}' because it does not exist.", crate::value::path_text(path))));
    }
    failed(name, format!("{written}: {what}"))
}

/// A failure of a command, `name: message`.
pub fn failed<T>(name: &str, message: impl std::fmt::Display) -> Res<T> {
    Err(Flow::Fail(format!("{name}: {message}")))
}

#[cfg(test)]
#[path = "builtins_tests.rs"]
mod tests;

#[cfg(test)]
pub(crate) mod testkit {
    //! What the commands' tests share: scripts run on a played computer, in a folder of their own.

    use crate::system::played::Played;
    use std::path::Path;
    use std::sync::Arc;

    /// Runs a script in `dir` on a played computer, giving its output, errors, exit code and the computer after.
    pub fn run_on(dir: &Path, played: Played, script: &str) -> (String, String, i32, Arc<Played>) {
        let played = Arc::new(played);
        let (mut shell, out, err) = crate::testing::shell_in(dir, Played::default());
        shell.system = played.clone();
        let code = shell.run_source(script);
        (out.text(), err.text(), code, played)
    }

    /// A script's output, run in a new folder, which must succeed saying nothing on the errors.
    pub fn ok(script: &str) -> String {
        let (out, err, code) = crate::testing::run(&crate::testing::temp_dir("cmd"), script);
        assert_eq!((err.as_str(), code), ("", 0), "{script}\n{out}");
        out
    }

    /// A script's errors and exit code, run in a new folder, which must fail.
    pub fn fails(script: &str) -> String {
        let (out, err, code) = crate::testing::run(&crate::testing::temp_dir("cmd"), script);
        assert_ne!(code, 0, "{script}\n{out}");
        err
    }
}
