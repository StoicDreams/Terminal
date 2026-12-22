//! Folders and files: cd, ls, cat, save, cp, mv, rm, mkdir, touch, exists, and paths.

use super::{Args, Call, failed, path_of, subjects};
use crate::paths::PathStyle;
use crate::shell::{Out, Res, Shell, values_text};
use crate::value::{FileInfo, FileKind, Value, path_text, utc_text};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub fn cd(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    // (Set-Location $null goes home, as no folder does)
    let target = match call.args.first().filter(|v| !(matches!(v, Value::Null) && crate::value::powershell_text())) {
        None => match shell.home() {
            Some(home) => home,
            None => return failed("cd", "no home folder is set"),
        },
        Some(Value::Str(s)) if s == "-" => match shell.env_var("OLDPWD") {
            Some(old) => PathBuf::from(old),
            None => return failed("cd", "no folder before this one"),
        },
        Some(value) => path_of(shell, value)?,
    };
    shell.change_dir(&target)
}

/// `pwd [--ps]`: the folder; --ps as PowerShell's PathInfo, which Get-Location and $PWD give: its Path (shown as a
/// table of it) and written as its path in text.
pub fn pwd(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("pwd", call.args, &call.bare, &["ps"])?;
    let text = path_text(&shell.cwd);
    if !args.has("ps") {
        shell.emit(out, Value::Str(text));
        return Ok(());
    }
    let windows = shell.system.os() == "windows";
    let root = if windows { text.split_once(':').map(|(d, _)| d.to_string()).unwrap_or_default() } else { "/".into() };
    let mut name = crate::value::Map::new();
    name.insert("Name", Value::Str(root.clone()));
    name.insert("Root", Value::Str(if windows { format!("{root}:\\") } else { "/".into() }));
    name.insert("ToString", Value::Str(root));
    let mut provider = crate::value::Map::new();
    provider.insert("Name", Value::from("FileSystem"));
    provider.insert("ToString", Value::from("Microsoft.PowerShell.Core\\FileSystem"));
    let mut info = crate::value::Map::new();
    info.insert("Path", Value::Str(text.clone()));
    info.insert("Drive", Value::map(name));
    info.insert("Provider", Value::map(provider));
    info.insert("ProviderPath", Value::Str(text.clone()));
    info.insert("ToString", Value::Str(text));
    // (Its table shows its Path alone, as PowerShell's format data has it)
    info.insert("PSView", Value::list(vec![Value::Int(0)]));
    shell.emit(out, Value::map(info));
    Ok(())
}

pub fn pushd(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let Some(value) = call.args.first() else { return failed("pushd", "needs a folder") };
    let target = path_of(shell, value)?;
    let before = shell.cwd.clone();
    shell.change_dir(&target)?;
    shell.dirs.push(before);
    Ok(())
}

pub fn popd(shell: &mut Shell, _call: Call, _out: &mut Out) -> Res<()> {
    let Some(before) = shell.dirs.pop() else { return failed("popd", "no folder was kept by pushd") };
    shell.change_dir(&before)
}

/// Whether a file is hidden: named with a leading dot on Linux and macOS, marked hidden on Windows (where a leading
/// dot means nothing, as PowerShell's Get-ChildItem shows .gitignore there). By the computer the shell runs on, not
/// the one proxsh was built for (2026-12-10: a played Linux on Windows listed .hidden as a file to show).
fn is_hidden(os: &str, path: &Path, name: &str) -> bool {
    if os != "windows" {
        return name.starts_with('.');
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        std::fs::symlink_metadata(path).is_ok_and(|m| m.file_attributes() & 0x2 != 0)
    }
    #[cfg(not(windows))]
    {
        // (Only Windows marks a file hidden)
        let _ = path;
        false
    }
}

pub fn ls(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse(
        "ls",
        call.args,
        &call.bare,
        &["a|all|force", "l|long", "R|recurse", "depth=", "dirs|directory", "files|file", "filter=", "name", "hidden", "d|itself"],
    )?;
    let only_hidden = args.has("hidden");
    let depth = args.number("ls", "depth")?;
    let recurse = args.has("recurse") || depth.is_some();
    let most_depth = if recurse { depth.map(|d| d.max(0) as usize).unwrap_or(usize::MAX) } else { 0 };
    let filter = args.text("filter");
    // (Paths piped to it are listed, as PowerShell binds them to Get-ChildItem's -Path; a null piped is the folder)
    let paths = match call.input {
        // (A null path is the folder, as Get-ChildItem $null lists it)
        _ if !args.rest.is_empty() => args.rest.iter().map(|p| if matches!(p, Value::Null) { Value::Str(".".into()) } else { p.clone() }).collect(),
        Some(items) => items.into_iter().map(|item| if matches!(item, Value::Null) { Value::Str(".".into()) } else { item }).collect(),
        None => vec![Value::Str(".".into())],
    };
    let mut found = Vec::new();
    for value in paths.into_iter().flat_map(Value::into_items) {
        let path = path_of(shell, &value)?;
        let meta = match std::fs::metadata(&path) {
            Ok(meta) => meta,
            // (Get-ChildItem -Recurse reads a path that isn't there as a name to find in its folder and below, finding
            // nothing without an error when none is: 2026-12-10, `-Path .\Docs -Recurse` with no Docs failed)
            Err(_) if recurse && crate::value::powershell_text() && path.parent().is_some_and(Path::is_dir) => {
                let (parent, leaf) = (path.parent().unwrap_or(&path).to_path_buf(), path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                let mut below = Vec::new();
                list_dir(shell.system.os(), &parent, "", 0, most_depth, args.has("all") || only_hidden, &mut below);
                found.extend(below.into_iter().filter(|f| Path::new(&f.name).file_name().is_some_and(|n| crate::glob::matches(&leaf, &n.to_string_lossy(), true))));
                continue;
            }
            Err(_) => return super::no_path("ls", &path, &value.to_text(), "no such file or folder"),
        };
        // (-d: a folder named is listed itself, not what's in it, as Unix's ls -d lists it)
        if meta.is_dir() && !args.has("itself") {
            list_dir(shell.system.os(), &path, "", 0, most_depth, args.has("all") || only_hidden, &mut found);
        } else {
            let file = FileInfo::read(&path, value.to_text()).map_err(|e| crate::shell::Flow::Fail(format!("ls: {e}")))?;
            found.push(file);
        }
    }
    for file in found {
        let short = Path::new(&file.name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(pattern) = &filter
            && !crate::glob::matches(pattern, &short, true)
        {
            continue;
        }
        if args.has("dirs") && file.kind != FileKind::Dir || args.has("files") && file.kind == FileKind::Dir {
            continue;
        }
        if only_hidden && !is_hidden(shell.system.os(), &file.path, &short) {
            continue;
        }
        let value = if args.has("long") {
            let size = if file.kind == FileKind::Dir { "-".to_string() } else { file.size.to_string() };
            let when = file.modified.map(utc_text).unwrap_or_default().replace('T', " ");
            let when = when.get(..16).unwrap_or(&when).to_string();
            let kind = match file.kind {
                FileKind::Dir => 'd',
                FileKind::Link => 'l',
                FileKind::File => '-',
            };
            Value::Str(format!("{kind} {size:>12} {when}  {}", file.name))
        } else if args.has("name") {
            Value::Str(file.name.clone())
        } else {
            Value::File(Rc::new(file))
        };
        shell.emit(out, value);
    }
    Ok(())
}

/// A folder's files, named from the folder first listed, with folders below to `most_depth`.
fn list_dir(os: &str, dir: &Path, prefix: &str, depth: usize, most_depth: usize, hidden: bool, found: &mut Vec<FileInfo>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut names: Vec<String> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort_by_key(|n| n.to_lowercase());
    let mut listed = Vec::new();
    for name in names {
        if !hidden && is_hidden(os, &dir.join(&name), &name) {
            continue;
        }
        let path = dir.join(&name);
        let shown = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let Ok(file) = FileInfo::read(&path, shown.clone()) else { continue };
        let is_dir = file.kind == FileKind::Dir && !path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink());
        listed.push((file, path, shown, is_dir));
    }
    // (A translated PowerShell script lists as Get-ChildItem does: a folder's folders, then its files, then what
    // each folder below holds)
    if crate::value::powershell_text() {
        listed.sort_by_key(|(file, ..)| file.kind != FileKind::Dir);
        let below: Vec<(PathBuf, String)> = listed.iter().filter(|(.., is_dir)| *is_dir).map(|(_, path, shown, _)| (path.clone(), shown.clone())).collect();
        found.extend(listed.into_iter().map(|(file, ..)| file));
        if depth < most_depth {
            for (path, shown) in below {
                list_dir(os, &path, &shown, depth + 1, most_depth, hidden, found);
            }
        }
        return;
    }
    for (file, path, shown, is_dir) in listed {
        found.push(file);
        if is_dir && depth < most_depth {
            list_dir(os, &path, &shown, depth + 1, most_depth, hidden, found);
        }
    }
}

pub fn cat(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("cat", call.args, &call.bare, &["lines", "raw", "head|totalcount=", "tail=", "bytes"])?;
    super::no_null_path(&args.rest)?;
    if args.has("bytes") {
        for value in args.rest.iter().flat_map(|v| v.clone().into_items()) {
            let path = path_of(shell, &value)?;
            let bytes = std::fs::read(&path).or_else(|e| failed("cat", format!("{}: {e}", value.to_text())))?;
            shell.emit(out, Value::list(bytes.into_iter().map(|b| Value::Int(i64::from(b))).collect()));
        }
        return Ok(());
    }
    let mut text = String::new();
    if args.rest.is_empty() {
        match call.input {
            Some(items) => text = values_text(&items),
            None => return failed("cat", "needs a file"),
        }
    }
    let by_lines = args.has("lines") || args.value("head").is_some() || args.value("tail").is_some();
    for value in args.rest.iter().flat_map(|v| v.clone().into_items()) {
        let path = path_of(shell, &value)?;
        // (Read as lines, a file's last line ends with it, so it isn't run into the next file's first, as Get-Content
        // gives each file's lines)
        if by_lines && !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        match std::fs::read(&path) {
            // (Text in UTF-16 with its byte order mark is read as such, as Get-Content reads it)
            Ok(bytes) => text.push_str(&super::portable::read_text_file(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return super::no_path("cat", &path, &value.to_text(), "no such file");
            }
            Err(e) => return failed("cat", format!("{}: {e}", value.to_text())),
        }
    }
    let head = args.number("cat", "head")?;
    let tail = args.number("cat", "tail")?;
    if by_lines {
        let mut lines: Vec<&str> = text.lines().collect();
        if let Some(n) = head {
            lines.truncate(n.max(0) as usize);
        }
        if let Some(n) = tail {
            let n = n.max(0) as usize;
            lines = lines.split_off(lines.len().saturating_sub(n));
        }
        if args.has("lines") {
            for line in lines {
                shell.emit(out, Value::Str(line.to_string()));
            }
            return Ok(());
        }
        text = lines.join("\n");
        text.push('\n');
    }
    shell.emit(out, Value::Str(text));
    Ok(())
}

/// `save [-a] [-n] [-p] [--bytes] [--format] file [values]`: --format writes a translated script's values as
/// PowerShell's Out-File and `>` do, shown as on an output 80 characters wide (objects as tables), where Set-Content
/// writes each value's text.
pub fn save(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let mut args = Args::parse("save", call.args, &call.bare, &["a|append", "n|no-newline", "f|force", "bytes", "p|parents", "format"])?;
    let mut rest = args.take_rest().into_iter();
    let Some(file) = rest.next() else { return failed("save", "needs a file") };
    super::no_null_path(std::slice::from_ref(&file))?;
    let values: Vec<Value> = if rest.len() > 0 { rest.collect() } else { call.input.unwrap_or_default() };
    let bytes: Vec<u8> = if args.has("bytes") {
        // (Each a byte, 0 to 255, as -AsByteStream takes them: one that isn't fails rather than being cut or left out)
        let mut bytes = Vec::new();
        for value in values.into_iter().flat_map(Value::into_items) {
            match value.as_int().and_then(|n| u8::try_from(n).ok()) {
                Some(b) => bytes.push(b),
                None => return failed("save", format!("'{}' isn't a byte (0 to 255)", value.to_text())),
            }
        }
        bytes
    } else {
        // (Whether the text ends with a line end it was given, which -n takes off)
        let mut ended = true;
        let mut text = if args.has("format") && crate::value::powershell_text() {
            let mut formatting = crate::ps_format::Formatting::default();
            formatting.plain = true;
            formatting.windows = shell.system.os() == "windows";
            let mut text: String = values.iter().flat_map(|v| formatting.lines(v)).map(|line| line + "\n").collect();
            if formatting.pending_blank {
                text.push('\n');
            }
            text
        } else if crate::value::powershell_text() {
            // (Set-Content writes each item's text, as .NET's ToString gives it: an object's as @{Name=value})
            // (-NoNewline writes them one after another, with no line between)
            let end = if args.has("no-newline") { "" } else { "\n" };
            ended = false;
            values.into_iter().flat_map(Value::into_items).map(|v| v.to_text() + end).collect()
        } else {
            values_text(&values)
        };
        if ended && args.has("no-newline") && text.ends_with('\n') {
            text.pop();
        }
        text.into_bytes()
    };
    let path = path_of(shell, &file)?;
    if args.has("parents")
        && let Some(dir) = path.parent()
    {
        std::fs::create_dir_all(dir).or_else(|e| failed("save", format!("{}: {e}", dir.display())))?;
    }
    let result = if args.has("append") { append(&path, &bytes) } else { write_whole(&path, &bytes) };
    result.or_else(|e| failed("save", format!("{}: {e}", file.to_text())))
}

/// Whether a path is `/dev/null`, which takes what's written and keeps nothing on every computer, as a redirect to
/// it does (2026-12-10: `save /dev/null x` failed on Windows, which has no such file).
fn is_null_device(path: &Path) -> bool {
    path == Path::new("/dev/null")
}

/// Adds bytes to the end of a file, making it when it isn't there.
pub(super) fn append(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if is_null_device(path) {
        return Ok(());
    }
    std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(bytes)
}

/// Writes a file whole or not at all: to a new file beside it, then put in its place, so a failure part way (a full
/// disk, a stopped program) leaves the file as it was. A link is written through to the file it names, the file
/// keeps its permissions, and one that couldn't be written in place isn't replaced.
pub(super) fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    write_whole_with(path, &mut |file| file.write_all(bytes))
}

/// As `write_whole`, the new file's bytes written by `fill`.
pub(super) fn write_whole_with(path: &Path, fill: &mut dyn FnMut(&mut std::fs::File) -> std::io::Result<()>) -> std::io::Result<()> {
    if is_null_device(path) {
        return Ok(());
    }
    let target = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
        _ => path.to_path_buf(),
    };
    let existing = std::fs::metadata(&target).ok();
    if let Some(meta) = &existing {
        if meta.is_dir() {
            return Err(std::io::Error::other("it is a folder"));
        }
        // (A file this user may not write stays as it is, as writing it in place would leave it)
        let mut file = std::fs::OpenOptions::new().write(true).open(&target)?;
        // (A device or pipe, as /dev/null, is written as it is)
        if !meta.is_file() {
            return fill(&mut file);
        }
    }
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = target.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    for _ in 0..100 {
        let temp = dir.join(format!(".{name}.{:08x}.tmp", super::data::next_random() as u32));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        // (Only this user's until it has the permissions of the file it replaces, which may be private)
        #[cfg(unix)]
        if existing.is_some() {
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        }
        let mut file = match options.open(&temp) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = fill(&mut file)
            .and_then(|()| existing.as_ref().map_or(Ok(()), |meta| file.set_permissions(meta.permissions())))
            .and_then(|()| file.sync_all())
            .and_then(|()| {
                drop(file);
                std::fs::rename(&temp, &target)
            });
        if written.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        return written;
    }
    Err(std::io::Error::other("couldn't make a file of its own beside it"))
}

/// The sources and the destination of cp and mv.
fn from_to(shell: &Shell, name: &str, rest: Vec<Value>) -> Res<(Vec<(PathBuf, String)>, PathBuf)> {
    super::no_null_path(&rest)?;
    let mut all: Vec<Value> = rest.into_iter().flat_map(Value::into_items).collect();
    if all.len() < 2 {
        return failed(name, "needs what to copy and where to");
    }
    if all.iter().any(names_nothing) {
        return failed(name, "an empty path names nothing");
    }
    let to = path_of(shell, &all.pop().expect("two"))?;
    let from = all.iter().map(|v| Ok((path_of(shell, v)?, v.to_text()))).collect::<Res<_>>()?;
    Ok((from, to))
}

/// Whether a value given as a path is empty text, which names no file (rather than the folder it would be read
/// from), as PowerShell refuses an empty path.
fn names_nothing(value: &Value) -> bool {
    !matches!(value, Value::File(_)) && value.to_text().is_empty()
}

/// A path with the links in the part of it that exists followed, so two ways of naming one place compare equal.
fn real(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        if let Ok(found) = std::fs::canonicalize(at) {
            return rest.into_iter().rev().fold(found, |p, part| p.join(part));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                at = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Whether two paths are one file (the same path, a link to it, or a hard link).
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            return x.dev() == y.dev() && x.ino() == y.ino();
        }
        false
    }
    #[cfg(not(unix))]
    {
        matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
    }
}

/// Copies a file, or a folder and all in it; a link to a folder below is copied as what it holds, and one leading
/// back to a folder being copied fails rather than copying forever.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    copy_below(from, to, &mut Vec::new())
}

fn copy_below(from: &Path, to: &Path, copying: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if from.is_dir() {
        let here = std::fs::canonicalize(from)?;
        if copying.contains(&here) {
            return Err(std::io::Error::other(format!("{} leads back to a folder being copied", from.display())));
        }
        copying.push(here);
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_below(&entry.path(), &to.join(entry.file_name()), copying)?;
        }
        copying.pop();
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// Deletes a link itself (never what it names): on Windows a link to a folder, or a junction, is taken away as a
/// folder is.
fn remove_link(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if cfg!(windows) => std::fs::remove_dir(path).map_err(|_| e),
        other => other,
    }
}

pub fn cp(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let mut args = Args::parse("cp", call.args, &call.bare, &["r|R|recurse", "f|force", "n|no-clobber"])?;
    let (from, to) = from_to(shell, "cp", args.take_rest())?;
    if from.len() > 1 && !to.is_dir() {
        return failed("cp", format!("{} isn't a folder to copy several into", to.display()));
    }
    for (path, written) in from {
        if !path.exists() {
            return super::no_path("cp", &path, &written, "no such file or folder");
        }
        if path.is_dir() && !args.has("recurse") {
            return failed("cp", format!("{written} is a folder: copy it with -r"));
        }
        let target = if to.is_dir() { to.join(path.file_name().unwrap_or_default()) } else { to.clone() };
        // (Named through a link or not: a folder copied into itself would copy forever, and a file copied onto itself
        // would be emptied before it was read)
        if path.is_dir() && (target.starts_with(&path) || real(&target).starts_with(real(&path))) {
            return failed("cp", format!("can't copy {written} into itself"));
        }
        if same_file(&path, &target) {
            return failed("cp", format!("can't copy {written} onto itself"));
        }
        if args.has("no-clobber") && target.symlink_metadata().is_ok() {
            return failed("cp", format!("{} already exists", path_text(&target)));
        }
        copy_tree(&path, &target).or_else(|e| failed("cp", format!("{written}: {e}")))?;
    }
    Ok(())
}

pub fn mv(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let mut args = Args::parse("mv", call.args, &call.bare, &["f|force", "n|no-clobber"])?;
    let (from, to) = from_to(shell, "mv", args.take_rest())?;
    if from.len() > 1 && !to.is_dir() {
        return failed("mv", format!("{} isn't a folder to move several into", to.display()));
    }
    for (path, written) in from {
        if path.symlink_metadata().is_err() {
            return super::no_path("mv", &path, &written, "no such file or folder");
        }
        let target = if to.is_dir() { to.join(path.file_name().unwrap_or_default()) } else { to.clone() };
        // (-n: one already there is kept, as Move-Item without -Force and File.Move keep it)
        if args.has("no-clobber") && target.symlink_metadata().is_ok() && !same_file(&path, &target) {
            return failed("mv", format!("{} already exists", path_text(&target)));
        }
        // (As cp: a folder moved into itself was copied into its own copy without end)
        if path.is_dir() && real(&target) != real(&path) && real(&target).starts_with(real(&path)) {
            return failed("mv", format!("can't move {written} into itself"));
        }
        if let Err(e) = std::fs::rename(&path, &target) {
            // (Into a folder of its name already there: what it holds is added to it)
            let merges = path.is_dir() && target.is_dir();
            if !merges && !another_drive(&e, &path, &target) {
                return failed("mv", format!("{written}: {e}"));
            }
            // (Copied, then removed)
            copy_tree(&path, &target).or_else(|e| failed("mv", format!("{written}: {e}")))?;
            let removed = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            removed.or_else(|e| failed("mv", format!("{written}: {e}")))?;
        }
    }
    Ok(())
}

/// Whether a rename failed since the two are on different drives, for which the file is copied instead.
fn another_drive(error: &std::io::Error, from: &Path, to: &Path) -> bool {
    // (Windows says only that it's denied for a folder)
    let drive = |path: &Path| path.components().next().filter(|c| matches!(c, std::path::Component::Prefix(_))).map(|c| c.as_os_str().to_ascii_lowercase());
    error.kind() == std::io::ErrorKind::CrossesDevices || (cfg!(windows) && drive(from) != drive(to))
}

/// The first of `path` and all in it that Remove-Item leaves without -Force: hidden, or not to be written.
pub(super) fn guarded(path: &Path) -> Option<PathBuf> {
    let meta = path.symlink_metadata().ok()?;
    #[cfg(windows)]
    let hidden = {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
        meta.file_attributes() & HIDDEN_OR_SYSTEM != 0
    };
    #[cfg(not(windows))]
    let hidden = path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'));
    if hidden || (meta.is_file() && meta.permissions().readonly()) {
        return Some(path.to_path_buf());
    }
    if !meta.is_dir() {
        return None;
    }
    std::fs::read_dir(path).ok()?.flatten().find_map(|entry| guarded(&entry.path()))
}

pub fn rm(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let mut args = Args::parse("rm", call.args, &call.bare, &["r|R|recurse", "f|force", "hidden"])?;
    // (Nothing piped to it deletes nothing, as Remove-Item given an empty pipeline does)
    let piped = call.input.is_some();
    super::no_null_path(&args.rest)?;
    let targets = subjects(call.input, args.take_rest());
    if targets.is_empty() && !args.has("force") && !piped {
        return failed("rm", "needs what to delete");
    }
    for value in targets {
        // (Empty text names nothing to delete: read as a path it would be this folder)
        if names_nothing(&value) {
            return failed("rm", "an empty path names nothing to delete");
        }
        let path = path_of(shell, &value)?;
        let Ok(meta) = path.symlink_metadata() else {
            if args.has("force") {
                continue;
            }
            return super::no_path("rm", &path, &value.to_text(), "no such file or folder");
        };
        // (A PowerShell script's, without -Force: looked for in all of a folder before anything in it is deleted)
        if crate::value::powershell_text()
            && !args.has("hidden")
            && let Some(kept) = guarded(&path)
        {
            return failed("rm", format!("{} is hidden or read only: delete it with -Force", path_text(&kept)));
        }
        let result = if meta.is_dir() {
            if !args.has("recurse") {
                let empty = std::fs::read_dir(&path).map(|mut d| d.next().is_none()).unwrap_or(false);
                if !empty {
                    return failed("rm", format!("{} is a folder with files in it: delete it with -r", value.to_text()));
                }
                std::fs::remove_dir(&path)
            } else {
                std::fs::remove_dir_all(&path)
            }
        } else if meta.file_type().is_symlink() {
            remove_link(&path)
        } else {
            std::fs::remove_file(&path)
        };
        result.or_else(|e| failed("rm", format!("{}: {e}", value.to_text())))?;
    }
    Ok(())
}

pub fn mkdir(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("mkdir", call.args, &call.bare, &["p|parents|force", "passthru"])?;
    super::no_null_path(&args.rest)?;
    if args.rest.is_empty() {
        return failed("mkdir", "needs a folder");
    }
    for value in args.rest.iter().flat_map(|v| v.clone().into_items()) {
        let path = path_of(shell, &value)?;
        if path.is_dir() {
            if args.has("parents") {
                if args.has("passthru") {
                    let dir = FileInfo::read(&path, value.to_text()).or_else(|e| failed("mkdir", format!("{}: {e}", value.to_text())))?;
                    shell.emit(out, Value::File(Rc::new(dir)));
                }
                continue;
            }
            return failed("mkdir", format!("{} already exists", value.to_text()));
        }
        std::fs::create_dir_all(&path).or_else(|e| failed("mkdir", format!("{}: {e}", value.to_text())))?;
        if args.has("passthru") {
            let dir = FileInfo::read(&path, value.to_text()).or_else(|e| failed("mkdir", format!("{}: {e}", value.to_text())))?;
            shell.emit(out, Value::File(Rc::new(dir)));
        }
    }
    Ok(())
}

pub fn touch(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("touch", call.args, &call.bare, &["p|parents", "passthru"])?;
    if args.rest.is_empty() {
        return failed("touch", "needs a file");
    }
    for value in args.rest.iter().flat_map(|v| v.clone().into_items()) {
        let path = path_of(shell, &value)?;
        // (-p: the folders above it made first, as New-Item -Force makes them)
        if args.has("parents")
            && let Some(dir) = path.parent()
        {
            std::fs::create_dir_all(dir).or_else(|e| failed("touch", format!("{}: {e}", dir.display())))?;
        }
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&path);
        file.and_then(|f| f.set_modified(std::time::SystemTime::now()))
            .or_else(|e| failed("touch", format!("{}: {e}", value.to_text())))?;
        if args.has("passthru") {
            let file = FileInfo::read(&path, value.to_text()).or_else(|e| failed("touch", format!("{}: {e}", value.to_text())))?;
            shell.emit(out, Value::File(Rc::new(file)));
        }
    }
    Ok(())
}

pub fn exists(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("exists", call.args, &call.bare, &["file|leaf", "dir|container"])?;
    let paths = subjects(call.input, args.take_rest());
    let found = !paths.is_empty()
        && paths.iter().all(|value| {
            let text = value.to_text();
            if text.is_empty() {
                return false;
            }
            if crate::value::powershell_text()
                && let Some(found) = on_powershell_drive(shell, &text)
            {
                return found;
            }
            // (A path on a drive the computer doesn't have isn't there, as Test-Path says)
            let Ok(path) = path_of(shell, value) else { return false };
            match (args.has("file"), args.has("dir")) {
                (true, _) => path.is_file(),
                (_, true) => path.is_dir(),
                _ => path.exists(),
            }
        });
    shell.emit(out, Value::Bool(found));
    shell.status = if found { 0 } else { 1 };
    Ok(())
}

/// For a translated script, whether `env:NAME`, `variable:NAME` or `function:NAME` (a `\` or `/` after the colon
/// too, the drive alone for its root) is there, as Test-Path reads PowerShell's drives; None for any other path.
fn on_powershell_drive(shell: &Shell, text: &str) -> Option<bool> {
    let (drive, name) = text.split_once(':')?;
    let name = name.trim_start_matches(['\\', '/']);
    let drive = drive.to_lowercase();
    if !matches!(drive.as_str(), "env" | "variable" | "function") {
        return None;
    }
    if name.is_empty() {
        return Some(true);
    }
    Some(match drive.as_str() {
        "env" => shell.env_var(name).is_some(),
        "variable" => shell.has_var(&crate::translate::variable_name(name)),
        _ => shell.function(name).is_some() || shell.function(&name.to_lowercase()).is_some(),
    })
}

pub fn test(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let (flag, value) = match call.args.as_slice() {
        [Value::Str(flag), value] if flag.starts_with('-') => (flag.as_str(), value),
        [value] => ("-e", value),
        _ => return failed("test", "needs -e, -f or -d and a path"),
    };
    let path = path_of(shell, value)?;
    let found = match flag {
        "-e" => path.exists(),
        "-f" => path.is_file(),
        "-d" => path.is_dir(),
        other => return failed("test", format!("no test {other}: -e, -f or -d")),
    };
    shell.status = if found { 0 } else { 1 };
    Ok(())
}

pub fn stat(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    super::no_null_path(&call.args)?;
    for value in subjects(call.input, call.args) {
        let path = path_of(shell, &value)?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| value.to_text());
        let file = FileInfo::read(&path, name).or_else(|_| super::no_path("stat", &path, &value.to_text(), "no such file or folder"))?;
        shell.emit(out, Value::File(Rc::new(file)));
    }
    Ok(())
}

/// `join-path [--ps] parts`: --ps joins as PowerShell's Join-Path does: `\` is `/` on Linux and macOS, and a path on
/// a drive the computer doesn't have (`C:` there) fails.
pub fn join_path(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("join-path", call.args, &call.bare, &["ps"])?;
    let ps = args.has("ps");
    if ps {
        super::no_null_path(&args.rest[..args.rest.len().min(1)])?;
    }
    let parts: Vec<Value> = args.rest.into_iter().flat_map(Value::into_items).collect();
    let Some((first, rest)) = parts.split_first() else { return failed("join-path", "needs parts to join") };
    if ps && let Some(drive) = shell.missing_drive(&first.to_text()) {
        return Err(crate::shell::Flow::Fail(format!("Cannot find drive. A drive with the name '{drive}' does not exist.")));
    }
    // (Joined as the computer the shell runs on writes paths, not as the one proxsh was built for)
    let style = shell.system.path_style();
    let mut path = first.to_text();
    for part in rest {
        let text = part.to_text();
        path = style.join(&path, text.trim_start_matches(['/', '\\']));
    }
    shell.emit(out, Value::Str(if ps { cmdlet_separators(shell, path) } else { path }));
    Ok(())
}

/// A path as PowerShell's path cmdlets write it: `\` as `/` on Linux and macOS, except a real path of the computer
/// running proxsh, which keeps that computer's separators (a played Linux on Windows).
fn cmdlet_separators(shell: &Shell, path: String) -> String {
    if shell.system.os() == "windows" || crate::shell::host_drive(&path) { path } else { path.replace('\\', "/") }
}

pub fn basename(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("basename", call.args, &call.bare, &["stem|leafbase", "ext|extension"])?;
    for value in subjects(call.input, args.take_rest()) {
        let text = value.to_text();
        // (`/` and `\` divide folders on every system here, as Split-Path reads them)
        let (stem, ext) = PathStyle::stem_and_extension(&text);
        let part = if args.has("stem") {
            stem
        } else if args.has("ext") {
            ext
        } else {
            PathStyle::leaf(&text)
        };
        shell.emit(out, Value::Str(part.to_string()));
    }
    Ok(())
}

/// `dirname [--ps] paths`: --ps as Split-Path gives it, `\` as `/` on Linux and macOS.
pub fn dirname(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let mut args = Args::parse("dirname", call.args, &call.bare, &["ps"])?;
    let style = shell.system.path_style();
    for value in subjects(call.input, args.take_rest()) {
        let parent = style.parent(&value.to_text());
        let parent = if args.has("ps") { cmdlet_separators(shell, parent) } else { parent };
        shell.emit(out, Value::Str(parent));
    }
    Ok(())
}

pub fn realpath(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    super::no_null_path(&call.args)?;
    for value in subjects(call.input, call.args) {
        let path = path_of(shell, &value)?;
        if path.symlink_metadata().is_err() {
            return super::no_path("realpath", &path, &value.to_text(), "no such file or folder");
        }
        shell.emit(out, Value::Str(path_text(&path)));
    }
    Ok(())
}

pub fn tempdir(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("tempdir", call.args, &call.bare, &["new"])?;
    let dir = shell.temp_folder();
    if !args.has("new") {
        shell.emit(out, Value::Str(dir));
        return Ok(());
    }
    // (A new folder of its own in it, as [IO.Directory]::CreateTempSubdirectory)
    let prefix = args.rest.first().map(Value::to_text).unwrap_or_default();
    for _ in 0..100 {
        let path = Path::new(&dir).join(format!("{prefix}{:08x}", super::data::next_random() as u32));
        // (For this user alone, as CreateTempSubdirectory makes it, so what's kept there isn't open to others)
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        match builder.create(&path) {
            Ok(()) => {
                shell.emit(out, Value::Str(path_text(&path)));
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return failed("tempdir", format!("{dir}: {e}")),
        }
    }
    failed("tempdir", "couldn't make a folder of its own")
}

/// .NET's UnixFileMode names and their bits.
const MODE_BITS: &[(&str, u32)] = &[
    ("otherexecute", 0o1),
    ("otherwrite", 0o2),
    ("otherread", 0o4),
    ("groupexecute", 0o10),
    ("groupwrite", 0o20),
    ("groupread", 0o40),
    ("userexecute", 0o100),
    ("userwrite", 0o200),
    ("userread", 0o400),
    ("stickybit", 0o1000),
    ("setgroup", 0o2000),
    ("setuser", 0o4000),
    ("none", 0),
];

/// A file mode from .NET's UnixFileMode names ("UserRead, UserWrite, UserExecute") or its number: octal digits as chmod
/// takes them (755, 0755, 0o755), or in a translated script the number itself, as .NET takes it (493).
fn mode_bits(mode: &Value) -> Option<u32> {
    if crate::value::powershell_text() {
        if let Some(n) = mode.as_int() {
            return u32::try_from(n).ok();
        }
    } else {
        let text = mode.to_text();
        let digits = text.strip_prefix("0o").unwrap_or(&text);
        if digits.starts_with(|c: char| c.is_ascii_digit()) {
            return u32::from_str_radix(digits, 8).ok().filter(|bits| *bits <= 0o7777);
        }
    }
    let mut bits = 0;
    for name in mode.to_text().split(',').map(|n| n.trim().to_lowercase()) {
        bits |= MODE_BITS.iter().find(|(n, _)| *n == name)?.1;
    }
    Some(bits)
}

/// `file-mode path mode`: sets a file's permissions on Linux and macOS, from .NET's UnixFileMode names ("UserRead,
/// UserWrite, UserExecute") or chmod's number, as [System.IO.File]::SetUnixFileMode does (which Windows hasn't).
pub fn file_mode(shell: &mut Shell, call: Call, _out: &mut Out) -> Res<()> {
    let [path, mode] = call.args.as_slice() else { return failed("file-mode", "needs a path and a mode") };
    let Some(bits) = mode_bits(mode) else { return failed("file-mode", format!("'{}' isn't a file mode: 755, or UserRead, UserWrite, UserExecute ...", mode.to_text())) };
    let path = path_of(shell, path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(bits)).map_err(|e| crate::shell::Flow::Fail(format!("file-mode: {}: {e}", path_text(&path))))
    }
    #[cfg(not(unix))]
    {
        let _ = (bits, path);
        failed("file-mode", "Windows has no Unix file modes")
    }
}

/// `link [--hard] target path`: makes a link at the path to the target (a symbolic one unless --hard), as New-Item
/// -ItemType SymbolicLink (or HardLink) -Target.
pub fn link(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("link", call.args, &call.bare, &["hard", "f|force"])?;
    let [target, at] = args.rest.as_slice() else { return failed("link", "needs a target and where the link goes") };
    let target_path = path_of(shell, target)?;
    let at_path = path_of(shell, at)?;
    if args.has("force") && at_path.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
        let _ = remove_link(&at_path);
    }
    let made = if args.has("hard") {
        std::fs::hard_link(&target_path, &at_path)
    } else {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&target_path, &at_path)
        }
        #[cfg(windows)]
        {
            if target_path.is_dir() { std::os::windows::fs::symlink_dir(&target_path, &at_path) } else { std::os::windows::fs::symlink_file(&target_path, &at_path) }
        }
    };
    made.or_else(|e| failed("link", format!("{}: {e}", at.to_text())))?;
    let file = FileInfo::read(&at_path, at.to_text()).map_err(|e| crate::shell::Flow::Fail(format!("link: {e}")))?;
    shell.emit(out, Value::File(Rc::new(file)));
    Ok(())
}

/// `full-path [--is-rooted] [--is-qualified] [--root] path`: a path made whole from the folder and tidied (`..` and
/// `.` taken out), whether or not it exists, as [IO.Path]::GetFullPath; --is-rooted says whether it starts from a
/// root or drive, as [IO.Path]::IsPathRooted, --is-qualified whether it names one place whatever the folder and
/// drive, as [IO.Path]::IsPathFullyQualified, --root its root as written (`/`, `C:\`, or empty for a relative path), as
/// [IO.Path]::GetPathRoot; --from a folder makes it whole from that folder in place of the shell's, as
/// [IO.Path]::GetFullPath(path, basePath). Each follows the paths of the computer the shell runs on.
pub fn full_path(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let args = Args::parse("full-path", call.args, &call.bare, &["is-rooted", "is-qualified", "root", "from="])?;
    let from = args.text("from").map(|base| whole_text(shell, &base, None));
    for value in super::subjects(call.input, args.rest.clone()) {
        let text = value.to_text();
        let style = shell.system.path_style();
        if args.has("is-rooted") {
            shell.emit(out, Value::Bool(style.is_rooted(&text)));
            continue;
        }
        if args.has("is-qualified") {
            shell.emit(out, Value::Bool(style.is_qualified(&text)));
            continue;
        }
        if args.has("root") {
            shell.emit(out, Value::Str(style.root(&text)));
            continue;
        }
        let whole = whole_text(shell, &text, from.as_deref());
        shell.emit(out, Value::Str(whole));
    }
    Ok(())
}

/// A path's text made whole from the shell's folder (with `~` as home) and tidied, as the computer the shell runs on
/// writes paths: what [IO.Path]::GetFullPath gives there, without reaching any file. From another whole folder
/// when one is given.
fn whole_text(shell: &Shell, text: &str, from: Option<&str>) -> String {
    let style = shell.system.path_style();
    // (A PowerShell script's `\` divides folders on every system, as Shell::path reads it)
    let text = if style != PathStyle::Windows && crate::value::powershell_text() { text.replace('\\', "/") } else { text.to_string() };
    let text = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => match shell.home() {
            Some(home) => style.join(&path_text(&home), rest.trim_start_matches(['/', '\\'])),
            None => text,
        },
        _ => text,
    };
    let from = from.map_or_else(|| path_text(&shell.cwd), String::from);
    style.normalize(&style.push(&from, &text))
}

/// `relative-path from to`: the path from one folder to another path, as [IO.Path]::GetRelativePath.
pub fn relative_path(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let [from, to] = call.args.as_slice() else { return failed("relative-path", "needs a folder and a path") };
    let style = shell.system.path_style();
    let whole = |value: &Value| match value {
        Value::File(file) => style.normalize(&path_text(&file.path)),
        other => whole_text(shell, &other.to_text(), None),
    };
    let (from, to) = (whole(from), whole(to));
    let ((from_root, a), (to_root, b)) = (style.parts(&from), style.parts(&to));
    // (Paths on other drives have no way between them but the whole path)
    if !style.same_name(&from_root, &to_root) {
        shell.emit(out, Value::Str(to));
        return Ok(());
    }
    let common = a.iter().zip(&b).take_while(|(x, y)| style.same_name(x, y)).count();
    let mut rel: Vec<&str> = vec![".."; a.len() - common];
    rel.extend(b[common..].iter().map(String::as_str));
    let text = rel.join(&style.separator().to_string());
    shell.emit(out, Value::Str(if text.is_empty() { ".".into() } else { text }));
    Ok(())
}

/// `special-folder name`: a folder by .NET's SpecialFolder name (Desktop, MyDocuments, ApplicationData,
/// LocalApplicationData, UserProfile, ProgramFiles, CommonApplicationData, Temp ...), as
/// [Environment]::GetFolderPath; empty when this computer has none.
pub fn special_folder(shell: &mut Shell, call: Call, out: &mut Out) -> Res<()> {
    let Some(name) = call.args.first().map(|v| v.to_text().to_lowercase()) else { return failed("special-folder", "needs a folder's name") };
    let home = shell.home().map(|h| path_text(&h)).unwrap_or_default();
    let env = |n: &str| shell.env_var(n).unwrap_or_default().to_string();
    let style = shell.system.path_style();
    let join = |base: &str, rest: &str| style.join(base, rest);
    let windows = shell.system.os() == "windows";
    let macos = shell.system.os() == "macos";
    let folder = match name.as_str() {
        "userprofile" => home.clone(),
        "desktop" | "desktopdirectory" => join(&home, "Desktop"),
        "mydocuments" | "personal" => join(&home, "Documents"),
        "mymusic" => join(&home, "Music"),
        "mypictures" => join(&home, "Pictures"),
        "myvideos" => join(&home, if macos { "Movies" } else { "Videos" }),
        "applicationdata" if windows => env("APPDATA"),
        "applicationdata" if macos => join(&home, "Library/Application Support"),
        "applicationdata" => {
            let config = env("XDG_CONFIG_HOME");
            if config.is_empty() { join(&home, ".config") } else { config }
        }
        "localapplicationdata" if windows => env("LOCALAPPDATA"),
        "localapplicationdata" if macos => join(&home, "Library/Application Support"),
        "localapplicationdata" => {
            let data = env("XDG_DATA_HOME");
            if data.is_empty() { join(&home, ".local/share") } else { data }
        }
        "commonapplicationdata" if windows => env("ProgramData"),
        "commonapplicationdata" => "/usr/share".into(),
        "programfiles" if windows => env("ProgramFiles"),
        "programfilesx86" if windows => env("ProgramFiles(x86)"),
        "system" if windows => join(&env("SystemRoot"), "System32"),
        "windows" if windows => env("SystemRoot"),
        "startup" if windows => join(&env("APPDATA"), "Microsoft\\Windows\\Start Menu\\Programs\\Startup"),
        "programs" if windows => join(&env("APPDATA"), "Microsoft\\Windows\\Start Menu\\Programs"),
        "fonts" if windows => join(&env("SystemRoot"), "Fonts"),
        "fonts" if macos => join(&home, "Library/Fonts"),
        "fonts" => join(&home, ".fonts"),
        "internetcache" | "templates" | "recent" | "favorites" | "cookies" | "history" if windows => join(&env("LOCALAPPDATA"), "Microsoft\\Windows"),
        _ => String::new(),
    };
    shell.emit(out, Value::Str(folder));
    Ok(())
}

#[cfg(test)]
#[path = "fs_tests.rs"]
mod tests;
