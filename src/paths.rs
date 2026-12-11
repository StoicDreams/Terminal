//! Path text as an operating system writes and reads it: its separator, what makes a path whole, its roots and
//! drives, and whether names differ by case. The commands that only work with a path's text (join-path, dirname,
//! full-path, relative-path ...) follow the computer the shell runs on as `System::os` names it, not the one proxsh
//! was built for, so a script prints the same paths wherever the computer it plays is run; real files are still
//! reached through the host's own paths.

/// How an operating system writes paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathStyle {
    Linux,
    Macos,
    Windows,
}

impl PathStyle {
    /// The style of an operating system by `$os`'s name for it (`linux`, `macos` or `windows`).
    pub fn of(os: &str) -> Self {
        match os {
            "windows" => PathStyle::Windows,
            "macos" => PathStyle::Macos,
            _ => PathStyle::Linux,
        }
    }

    /// The separator written between folders: `\` on Windows, `/` elsewhere.
    pub fn separator(self) -> char {
        if self == PathStyle::Windows { '\\' } else { '/' }
    }

    /// The separator between paths in a list such as PATH or PSModulePath: `;` on Windows, `:` elsewhere.
    pub fn list_separator(self) -> char {
        if self == PathStyle::Windows { ';' } else { ':' }
    }

    /// Whether a character divides folders: `/` everywhere, and `\` too on Windows.
    pub fn is_separator(self, c: char) -> bool {
        c == '/' || (c == '\\' && self == PathStyle::Windows)
    }

    /// Whether names that differ only by case are one name, as .NET compares paths: on Windows and macOS.
    pub fn ignores_case(self) -> bool {
        self != PathStyle::Linux
    }

    /// Whether two names are the same name here.
    pub fn same_name(self, a: &str, b: &str) -> bool {
        if self.ignores_case() { a.to_lowercase() == b.to_lowercase() } else { a == b }
    }

    /// How long a Windows path's prefix is: a drive (`C:`), a share (`\\server\share`) or a device or verbatim path's
    /// (`\\?\C:`, `\\.\pipe`). None elsewhere.
    fn prefix_len(self, text: &str) -> usize {
        if self != PathStyle::Windows {
            return 0;
        }
        let bytes = text.as_bytes();
        let sep = |b: u8| b == b'/' || b == b'\\';
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return 2;
        }
        if bytes.len() < 3 || !sep(bytes[0]) || !sep(bytes[1]) || sep(bytes[2]) {
            return 0;
        }
        // (The end of the segment starting at an index: the next separator, or the text's end)
        let segment_end = |from: usize| bytes[from..].iter().position(|b| sep(*b)).map_or(bytes.len(), |i| from + i);
        if matches!(bytes[2], b'?' | b'.') && bytes.get(3).is_some_and(|b| sep(*b)) {
            // (`\\?\C:` or `\\?\UNC\server\share`, `\\.\device`)
            let first = segment_end(4);
            let named = &text[4..first];
            if named.eq_ignore_ascii_case("UNC") && first < bytes.len() {
                let server = segment_end(first + 1);
                return if server < bytes.len() { segment_end(server + 1) } else { server };
            }
            return first;
        }
        let server = segment_end(2);
        if server < bytes.len() { segment_end(server + 1) } else { server }
    }

    /// Whether a path starts from a root or a drive, as [IO.Path]::IsPathRooted says: `/x` everywhere, and `\x`,
    /// `C:\x`, `C:x` and `\\server\share` on Windows.
    pub fn is_rooted(self, text: &str) -> bool {
        text.chars().next().is_some_and(|c| self.is_separator(c)) || self.prefix_len(text) > 0
    }

    /// Whether a path names one place whatever the folder or drive, as [IO.Path]::IsPathFullyQualified says: `/x`
    /// elsewhere; on Windows `C:\x` and `\\server\share`, but not `\x` (on the folder's drive) or `C:x` (from that
    /// drive's folder).
    pub fn is_qualified(self, text: &str) -> bool {
        if self != PathStyle::Windows {
            return text.starts_with('/');
        }
        let (prefix, rooted, _) = self.split(text);
        prefix.starts_with('\\') || (!prefix.is_empty() && rooted)
    }

    /// A path's root, as [IO.Path]::GetPathRoot gives it: `/` or empty elsewhere; on Windows its drive or share and
    /// the separator after it (`C:\`, `C:`, `\`, `\\server\share\`), written with `\`.
    pub fn root(self, text: &str) -> String {
        let (prefix, rooted, _) = self.split(text);
        let mut root = prefix;
        if rooted {
            root.push(self.separator());
        }
        root
    }

    /// A path's prefix (written with the separator of this style), whether a root follows it, and its names.
    fn split(self, text: &str) -> (String, bool, Vec<&str>) {
        let at = self.prefix_len(text);
        let prefix: String = text[..at].chars().map(|c| if self.is_separator(c) { self.separator() } else { c }).collect();
        let rest = &text[at..];
        let rooted = rest.chars().next().is_some_and(|c| self.is_separator(c));
        let names = rest.split(|c| self.is_separator(c)).filter(|n| !n.is_empty()).collect();
        (prefix, rooted, names)
    }

    /// A part put on the end of a path with one separator between, as Join-Path and [IO.Path]::Join put it, whatever
    /// the part is (`a` and `C:\x` are `a\C:\x`).
    pub fn join(self, base: &str, part: &str) -> String {
        let mut joined = base.to_string();
        if !base.is_empty() && !base.ends_with(|c| self.is_separator(c)) {
            joined.push(self.separator());
        }
        joined.push_str(part);
        joined
    }

    /// A part put on the end of a path, as Rust's `PathBuf::push` puts one on that system: a whole part takes the
    /// path's place, a part from the root (`\x` on Windows) keeps only the path's drive, and anything else is
    /// joined with one separator.
    pub fn push(self, base: &str, part: &str) -> String {
        if self.prefix_len(part) > 0 {
            return part.to_string();
        }
        if part.starts_with(|c| self.is_separator(c)) {
            // (From the root of the drive the path is on: the whole root elsewhere)
            return format!("{}{part}", &base[..self.prefix_len(base)]);
        }
        let mut joined = base.to_string();
        let base_prefix = self.prefix_len(base);
        // (No separator after a drive alone, `C:` and `x` being `C:x`)
        let drive_alone = base_prefix == 2 && base.len() == 2;
        if !base.is_empty() && !drive_alone && !base.ends_with(|c| self.is_separator(c)) {
            joined.push(self.separator());
        }
        joined.push_str(part);
        joined
    }

    /// A path without `.` and with `..` taken back, as text reads it, written with this style's separator; `.` when
    /// nothing is left.
    pub fn normalize(self, text: &str) -> String {
        let (prefix, rooted, names) = self.split(text);
        let mut kept: Vec<&str> = Vec::new();
        for name in names {
            match name {
                "." => {}
                ".." => match kept.last() {
                    Some(&last) if last != ".." => {
                        kept.pop();
                    }
                    // (Above the root is the root)
                    _ if rooted || !prefix.is_empty() => {}
                    _ => kept.push(name),
                },
                other => kept.push(other),
            }
        }
        let sep = self.separator().to_string();
        let mut whole = prefix;
        if rooted {
            whole.push_str(&sep);
        }
        whole.push_str(&kept.join(&sep));
        if whole.is_empty() { ".".into() } else { whole }
    }

    /// A whole, tidied path's root (as `root` gives it) and its names, to compare paths by.
    pub fn parts(self, text: &str) -> (String, Vec<String>) {
        let whole = self.normalize(text);
        let root = self.root(&whole);
        let names = self.split(&whole).2.into_iter().filter(|n| *n != ".").map(String::from).collect();
        (root, names)
    }

    /// The folder a path is in, as Split-Path and [IO.Path]::GetDirectoryName give it: empty for a name alone or a
    /// root, the root for a name in a root (`/`, `C:\`), written with `\` on Windows. `\` divides folders here on
    /// every system, as PowerShell's Split-Path reads it.
    pub fn parent(self, text: &str) -> String {
        let trimmed = text.trim_end_matches(['/', '\\']);
        let parent = match trimmed.rfind(['/', '\\']) {
            Some(0) => &trimmed[..1],
            // (A name in a drive's root is in that root: `C:\a` is in `C:\`)
            Some(2) if self.prefix_len(trimmed) == 2 => &trimmed[..3],
            Some(i) => &trimmed[..i],
            None => "",
        };
        if self == PathStyle::Windows { parent.replace('/', "\\") } else { parent.to_string() }
    }

    /// The last name in a path (`/` and `\` both divide folders), as Split-Path -Leaf gives it.
    pub fn leaf(text: &str) -> &str {
        let trimmed = text.trim_end_matches(['/', '\\']);
        trimmed.rsplit(['/', '\\']).next().unwrap_or_default()
    }

    /// A path's last name without its extension and its extension (with its dot), as Rust reads them: a name
    /// starting with its only dot (`.bashrc`) has none, and `.` and `..` have neither.
    pub fn stem_and_extension(text: &str) -> (&str, &str) {
        let name = Self::leaf(text);
        if name == "." || name == ".." {
            return ("", "");
        }
        match name.rfind('.') {
            Some(0) | None => (name, ""),
            Some(dot) => (&name[..dot], &name[dot..]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PathStyle::{self, Linux, Macos, Windows};

    #[test]
    fn styles_come_from_the_os_name() {
        assert_eq!([PathStyle::of("linux"), PathStyle::of("macos"), PathStyle::of("windows"), PathStyle::of("other")], [Linux, Macos, Windows, Linux]);
        assert_eq!([Linux.separator(), Macos.separator(), Windows.separator()], ['/', '/', '\\']);
        assert_eq!([Linux.list_separator(), Macos.list_separator(), Windows.list_separator()], [':', ':', ';']);
        assert!(Windows.is_separator('\\') && !Linux.is_separator('\\') && Linux.is_separator('/'));
        assert!(Windows.same_name("Ab", "aB") && Macos.same_name("Ab", "aB") && !Linux.same_name("Ab", "aB"));
    }

    #[test]
    fn rooted_paths_and_roots_are_each_systems_own() {
        for text in ["/x", "\\x", "C:\\x", "C:x", "c:/x", "\\\\server\\share\\x"] {
            assert!(Windows.is_rooted(text), "{text}");
        }
        assert!(!Windows.is_rooted("x") && !Windows.is_rooted("1:x") && !Windows.is_rooted(""));
        assert!(Linux.is_rooted("/x") && !Linux.is_rooted("\\x") && !Linux.is_rooted("C:\\x") && !Macos.is_rooted("C:x"));
        let qualified = |style: PathStyle| ["/x", "\\x", "C:\\x", "C:/x", "C:x", "x", "\\\\srv\\share", "\\\\?\\C:\\x"].map(|t| style.is_qualified(t));
        assert_eq!(qualified(Windows), [false, false, true, true, false, false, true, true]);
        assert_eq!(qualified(Linux), [true, false, false, false, false, false, false, false]);
        let roots = |style: PathStyle| ["/a/b", "a", "C:\\a", "C:a", "C:/a", "\\a", "\\\\srv\\share\\a", "\\\\?\\C:\\a"].map(|t| style.root(t));
        assert_eq!(roots(Windows), ["\\", "", "C:\\", "C:", "C:\\", "\\", "\\\\srv\\share\\", "\\\\?\\C:\\"]);
        assert_eq!(roots(Linux), ["/", "", "", "", "", "", "", ""]);
    }

    #[test]
    fn parts_are_pushed_as_each_system_pushes_them() {
        assert_eq!(Linux.push("a", "b"), "a/b");
        assert_eq!(Linux.push("a/", "b"), "a/b");
        assert_eq!(Linux.push("a", "/b"), "/b");
        assert_eq!(Linux.push("a", "C:\\b"), "a/C:\\b");
        assert_eq!(Linux.push("", "b"), "b");
        assert_eq!(Linux.push("a", ""), "a/");
        assert_eq!(Windows.push("a", "b"), "a\\b");
        assert_eq!(Windows.push("a/", "b"), "a/b");
        assert_eq!(Windows.push("a\\", "b"), "a\\b");
        assert_eq!(Windows.push("a", "C:\\b"), "C:\\b");
        assert_eq!(Windows.push("a", "C:b"), "C:b");
        assert_eq!(Windows.push("C:", "b"), "C:b");
        assert_eq!(Windows.push("C:\\x", "\\b"), "C:\\b");
        assert_eq!(Windows.push("a", "\\\\srv\\share"), "\\\\srv\\share");
        assert_eq!(Windows.push("", "b"), "b");
        // (Joined, a whole part is put on too)
        assert_eq!(Windows.join("a", "C:\\b"), "a\\C:\\b");
        assert_eq!(Windows.join("C:", "b"), "C:\\b");
        assert_eq!(Windows.join("a/", "b"), "a/b");
        assert_eq!(Linux.join("a", "b"), "a/b");
        assert_eq!(Linux.join("a\\", "b"), "a\\/b");
        assert_eq!(Linux.join("", "b"), "b");
    }

    #[test]
    fn paths_are_tidied_with_each_systems_separator() {
        assert_eq!(Linux.normalize("/a/./b/../c"), "/a/c");
        assert_eq!(Linux.normalize("/../a"), "/a");
        assert_eq!(Linux.normalize("../a/.."), "..");
        assert_eq!(Linux.normalize("a/.."), ".");
        assert_eq!(Linux.normalize("a\\b"), "a\\b");
        assert_eq!(Windows.normalize("C:/a/./b/../c"), "C:\\a\\c");
        assert_eq!(Windows.normalize("C:\\..\\a"), "C:\\a");
        assert_eq!(Windows.normalize("a/b"), "a\\b");
        assert_eq!(Windows.normalize("\\\\srv\\share\\x\\..\\y"), "\\\\srv\\share\\y");
        assert_eq!(Windows.parts("C:\\A\\b"), ("C:\\".to_string(), vec!["A".to_string(), "b".to_string()]));
    }

    #[test]
    fn parents_leaves_and_extensions_are_read_from_the_text() {
        assert_eq!(Linux.parent("a/b/c.txt"), "a/b");
        assert_eq!(Linux.parent("/top"), "/");
        assert_eq!(Linux.parent("a\\b\\c"), "a\\b");
        assert_eq!(Linux.parent("c.txt"), "");
        assert_eq!(Windows.parent("C:\\a\\b"), "C:\\a");
        assert_eq!(Windows.parent("C:\\a"), "C:\\");
        assert_eq!(Windows.parent("C:/a"), "C:\\");
        assert_eq!(Windows.parent("C:\\"), "");
        assert_eq!(Windows.parent("a/b/c.txt"), "a\\b");
        assert_eq!(Windows.parent("\\top"), "\\");
        assert_eq!(PathStyle::leaf("C:\\a\\b.txt"), "b.txt");
        assert_eq!(PathStyle::leaf("a/b/"), "b");
        assert_eq!(PathStyle::stem_and_extension("a/c.tar.gz"), ("c.tar", ".gz"));
        assert_eq!(PathStyle::stem_and_extension("C:\\a\\.bashrc"), (".bashrc", ""));
        assert_eq!(PathStyle::stem_and_extension("a\\noext"), ("noext", ""));
        assert_eq!(PathStyle::stem_and_extension("a/.."), ("", ""));
    }
}
