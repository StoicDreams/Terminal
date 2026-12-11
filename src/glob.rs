//! Patterns with `*`, `?` and `[...]`: matching names, and finding the files a pattern names.

use std::path::{Path, PathBuf};

/// Whether `pattern` has anything that matches more than itself.
pub fn is_pattern(text: &str) -> bool {
    text.contains(['*', '?']) || (text.contains('[') && text.contains(']'))
}

/// Text as a pattern that matches only itself: `*`, `?` and `[` each in a class of its own.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '*' | '?' | '[' => {
                out.push('[');
                out.push(c);
                out.push(']');
            }
            c => out.push(c),
        }
    }
    out
}

/// Whether `text` matches `pattern`, in time that grows with the pattern times the text, never more, however many
/// `*` it has (a `*` that fails moves on from the last `*` only).
pub fn matches(pattern: &str, text: &str, ignore_case: bool) -> bool {
    let fold = |c: char| if ignore_case { c.to_lowercase().next().unwrap_or(c) } else { c };
    let p: Vec<char> = pattern.chars().map(fold).collect();
    let t: Vec<char> = text.chars().map(fold).collect();
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() {
            match p[pi] {
                '*' => {
                    star = Some((pi, ti));
                    pi += 1;
                    continue;
                }
                '?' => {
                    pi += 1;
                    ti += 1;
                    continue;
                }
                '[' => {
                    if let Some((matched, len)) = class(&p[pi..], t[ti]) {
                        if matched {
                            pi += len;
                            ti += 1;
                            continue;
                        }
                    } else if t[ti] == '[' {
                        pi += 1;
                        ti += 1;
                        continue;
                    }
                }
                c if c == t[ti] => {
                    pi += 1;
                    ti += 1;
                    continue;
                }
                _ => {}
            }
        }
        match star {
            Some((sp, st)) => {
                pi = sp + 1;
                ti = st + 1;
                star = Some((sp, st + 1));
            }
            None => return false,
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// A `[...]` class at the start of `p`: whether `c` is in it, and its length, or none when it isn't closed.
fn class(p: &[char], c: char) -> Option<(bool, usize)> {
    let mut i = 1;
    let negate = matches!(p.get(1), Some('!' | '^'));
    if negate {
        i += 1;
    }
    let mut found = false;
    let mut first = true;
    while i < p.len() {
        if p[i] == ']' && !first {
            return Some((found != negate, i + 1));
        }
        first = false;
        if p.get(i + 1) == Some(&'-') && p.get(i + 2).is_some_and(|&e| e != ']') {
            if p[i] <= c && c <= p[i + 2] {
                found = true;
            }
            i += 3;
        } else {
            if p[i] == c {
                found = true;
            }
            i += 1;
        }
    }
    None
}

/// The paths `pattern` names from `cwd`, written as the pattern was (relative stays relative), sorted. Hidden names
/// match only a pattern part that starts with `.`.
pub fn expand(pattern: &str, cwd: &Path) -> Vec<String> {
    let normalized = pattern.replace('\\', "/");
    let absolute = Path::new(pattern).is_absolute() || normalized.starts_with('/');
    let parts: Vec<&str> = normalized.split('/').collect();
    let (mut found, start): (Vec<(PathBuf, String)>, usize) = if absolute {
        // The root, with a Windows drive when the pattern has one
        let root = if normalized.starts_with('/') { "/".to_string() } else { format!("{}/", parts[0]) };
        (vec![(PathBuf::from(&root), root.clone())], 1)
    } else {
        (vec![(cwd.to_path_buf(), String::new())], 0)
    };
    for (i, part) in parts.iter().enumerate().skip(start) {
        let last = i == parts.len() - 1;
        if part.is_empty() {
            continue;
        }
        let mut next = Vec::new();
        for (dir, written) in &found {
            let join = |name: &str| {
                if written.is_empty() || written.ends_with('/') { format!("{written}{name}") } else { format!("{written}/{name}") }
            };
            if !is_pattern(part) {
                let path = dir.join(part);
                if last && path.symlink_metadata().is_ok() || !last && path.is_dir() {
                    next.push((path, join(part)));
                }
                continue;
            }
            let Ok(entries) = std::fs::read_dir(dir) else { continue };
            let mut names: Vec<String> =
                entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            for name in names {
                if name.starts_with('.') && !part.starts_with('.') {
                    continue;
                }
                if matches(part, &name, cfg!(windows)) {
                    let path = dir.join(&name);
                    if last || path.is_dir() {
                        next.push((path, join(&name)));
                    }
                }
            }
        }
        found = next;
    }
    let mut written: Vec<String> = found.into_iter().map(|(_, w)| w).collect();
    written.sort();
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stars_questions_and_classes_match() {
        assert!(matches("*.rs", "main.rs", false));
        assert!(!matches("*.rs", "main.rsx", false));
        assert!(matches("a?c", "abc", false));
        assert!(matches("[a-c]x", "bx", false));
        assert!(!matches("[!a-c]x", "bx", false));
        assert!(matches("*.MIN.js", "app.min.js", true));
        assert!(!matches("*.MIN.js", "app.min.js", false));
        assert!(matches("*", "", false));
        assert!(matches("[x", "[x", false));
        assert!(!matches("[x", "ax", false));
        assert!(matches("[abc]x", "bx", false));
        assert!(!matches("[a-c]", "d", false));
        assert!(!matches("[abc]x", "dx", false));
        assert!(matches("[]a]", "]", false));
        assert!(matches("[a-]", "-", false));
        assert!(matches("[^a]", "b", false));
        assert!(matches("a*b*c", "aXbYc", false));
        assert!(!matches("abc", "ab", false));
        assert!(!matches("ab", "abc", false));
        assert!(is_pattern("a[1]") && is_pattern("?") && !is_pattern("a[1") && !is_pattern("plain"));
    }

    #[test]
    fn escaped_text_matches_only_itself() {
        for text in ["a*b", "x?[1]", "[", "plain"] {
            assert!(matches(&escape(text), text, false), "{text}");
        }
        assert!(!matches(&escape("a*"), "abc", false));
        assert!(!matches(&escape("?"), "x", false));
    }

    #[test]
    fn many_stars_against_long_text_end_quickly() {
        let pattern = "*a".repeat(40) + "b";
        let text = "a".repeat(10_000);
        assert!(!matches(&pattern, &text, false));
    }

    #[test]
    fn patterns_name_files_as_written() {
        let dir = std::env::temp_dir().join(format!("proxsh-glob-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/inner")).unwrap();
        for file in ["src/a.rs", "src/b.rs", "src/c.txt", "src/.hidden.rs", "src/inner/d.rs"] {
            std::fs::write(dir.join(file), "").unwrap();
        }
        assert_eq!(expand("src/*.rs", &dir), ["src/a.rs", "src/b.rs"]);
        assert_eq!(expand("src/.*.rs", &dir), ["src/.hidden.rs"]);
        assert_eq!(expand("*/*/*.rs", &dir), ["src/inner/d.rs"]);
        assert!(expand("*.none", &dir).is_empty());
        assert_eq!(expand("src//*.txt", &dir), ["src/c.txt"]);
        assert_eq!(expand("src/inner/d.rs", &dir), ["src/inner/d.rs"]);
        assert!(expand("missing/*.rs", &dir).is_empty());
        assert!(expand("src/none.rs", &dir).is_empty());
        assert!(expand("*/a.rs/*", &dir).is_empty());
        assert_eq!(expand("sr?/inner", &dir), ["src/inner"]);
        let absolute = expand(&format!("{}/src/?.txt", dir.to_string_lossy().replace('\\', "/")), &dir);
        assert_eq!(absolute.len(), 1);
        assert!(absolute[0].ends_with("src/c.txt"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
