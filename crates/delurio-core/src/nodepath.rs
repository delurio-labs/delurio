//! Node's `path` (POSIX) as the TypeScript checker used it, so that every file name in the output is written alike:
//! `join`, `resolve`, `relative`, `dirname`, `basename`, `extname`. Paths are strings, `/` separated.
//!
//! On Windows a path may also begin at a drive (`D:\shop`, `d:/shop`) or a share (`\\server\share`), and `\` separates
//! too. It is written with `/` there as well (`D:/shop`, the drive's letter a capital), which Windows opens alike, so
//! nothing else in the checker has two separators to know. Elsewhere `\` and `:` are letters of a name.

use std::borrow::Cow;

/// which system's paths these are: this one's, but for the tests
#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Posix,
    Windows,
}

const HERE: Style = if cfg!(windows) { Style::Windows } else { Style::Posix };

impl Style {
    /// the path with `/` alone between its parts, a drive's letter a capital, and without the `\\?\` that
    /// `canonicalize` puts before one
    fn slashed(self, p: &str) -> Cow<'_, str> {
        if self == Style::Posix {
            return Cow::Borrowed(p);
        }
        let mut p = if p.contains('\\') { Cow::Owned(p.replace('\\', "/")) } else { Cow::Borrowed(p) };
        if let Some(rest) = p.strip_prefix("//?/UNC/") {
            p = Cow::Owned(format!("//{rest}"));
        } else if let Some(rest) = p.strip_prefix("//?/") {
            p = Cow::Owned(rest.to_string());
        }
        if has_drive(&p) && p.as_bytes()[0].is_ascii_lowercase() {
            p.to_mut()[..1].make_ascii_uppercase();
        }
        p
    }

    /// how many bytes of a slashed path are its root, which `..` never leaves: `/`, `D:/` or `//server/share/` (its last
    /// `/` may be left out at the path's end); 0 of a relative one
    fn root(self, p: &str) -> usize {
        if self == Style::Windows {
            if has_drive(p) && p[2..].starts_with('/') {
                return 3;
            }
            if let Some(share) = p.strip_prefix("//") {
                let mut parts = share.splitn(3, '/');
                if let (Some(server), Some(name)) = (parts.next(), parts.next())
                    && !server.is_empty()
                    && !name.is_empty()
                {
                    return (2 + server.len() + 1 + name.len() + 1).min(p.len());
                }
            }
        }
        usize::from(p.starts_with('/'))
    }

    /// whether the slashed path names one place whatever the working directory is. Windows' `/shop` does not: it is on
    /// the working directory's drive.
    fn is_whole(self, p: &str) -> bool {
        self.root(p) > usize::from(self == Style::Windows)
    }

    fn normalize(self, p: &str) -> String {
        if p.is_empty() {
            return ".".to_string();
        }
        let p = self.slashed(p);
        let (root, rest) = p.split_at(self.root(&p));
        let mut body = normalize_parts(rest, root.is_empty());
        if body.is_empty() && root.is_empty() {
            body = ".".to_string();
        }
        if !body.is_empty() && rest.ends_with('/') {
            body.push('/');
        }
        under(root, &body)
    }

    fn join(self, parts: &[&str]) -> String {
        let mut parts = parts.iter().filter(|p| !p.is_empty());
        let Some(first) = parts.next() else { return ".".to_string() };
        let mut joined = self.slashed(first).into_owned();
        // `/` and `a/b` are no server and share
        if self == Style::Windows && self.root(&joined) == 1 {
            joined.truncate(joined.trim_end_matches('/').len().max(1));
        }
        for p in parts {
            if !joined.ends_with('/') || self == Style::Posix {
                joined.push('/');
            }
            joined.push_str(p);
        }
        self.normalize(&joined)
    }

    fn resolve(self, parts: &[&str], cwd: impl FnOnce() -> String) -> String {
        let parts: Vec<Cow<'_, str>> = parts.iter().filter(|p| !p.is_empty()).map(|p| self.slashed(p)).collect();
        let from = parts.iter().rposition(|p| self.is_whole(p));
        let mut resolved = from.map_or_else(|| self.slashed(&cwd()).into_owned(), |at| parts[at].to_string());
        for p in &parts[from.map_or(0, |at| at + 1)..] {
            if p.starts_with('/') {
                // Windows' alone: from the root of the drive so far
                resolved.truncate(self.root(&resolved));
            }
            resolved.push('/');
            resolved.push_str(p);
        }
        let root = self.root(&resolved);
        let body = normalize_parts(&resolved[root..], false);
        if root == 0 { format!("/{body}") } else { under(&resolved[..root], &body) }
    }

    fn relative(self, from: &str, to: &str) -> String {
        if from == to {
            return String::new();
        }
        let ((from_root, from), (to_root, rest)) = (from.split_at(self.root(from)), to.split_at(self.root(to)));
        if from_root.trim_end_matches('/') != to_root.trim_end_matches('/') {
            // no path leads from one drive to another
            return to.to_string();
        }
        let f: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
        let t: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        let common = f.iter().zip(&t).take_while(|(a, b)| a == b).count();
        let mut out: Vec<&str> = std::iter::repeat_n("..", f.len() - common).collect();
        out.extend(&t[common..]);
        out.join("/")
    }

    fn dirname(self, p: &str) -> String {
        if p.is_empty() {
            return ".".to_string();
        }
        let p = self.slashed(p);
        let (root, rest) = p.split_at(self.root(&p));
        let folder = rest.trim_end_matches('/').rfind('/').map_or("", |i| rest[..i].trim_end_matches('/'));
        match (root, folder) {
            ("", "") => if rest.trim_end_matches('/').contains('/') { "/" } else { "." }.to_string(),
            _ => format!("{root}{folder}"),
        }
    }

    fn basename(self, p: &str) -> String {
        let p = self.slashed(p);
        let trimmed = p[self.root(&p)..].trim_end_matches('/');
        trimmed.rfind('/').map_or(trimmed, |i| &trimmed[i + 1..]).to_string()
    }
}

/// whether the path begins with a drive's letter and its colon
fn has_drive(p: &str) -> bool {
    matches!(p.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
}

/// the normal parts `body` under `root`
fn under(root: &str, body: &str) -> String {
    let between = if root.is_empty() || root.ends_with('/') || body.is_empty() { "" } else { "/" };
    format!("{root}{between}{body}")
}

/// `path.normalize`'s core: `.` and `..` resolved, separators collapsed
fn normalize_parts(path: &str, allow_above_root: bool) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if out.last().is_some_and(|p| *p != "..") {
                    out.pop();
                } else if allow_above_root {
                    out.push("..");
                }
            }
            p => out.push(p),
        }
    }
    out.join("/")
}

/// the path as the checker writes it: on Windows with `/` alone between its parts, elsewhere as it is
pub fn slashed(p: &str) -> Cow<'_, str> {
    HERE.slashed(p)
}

/// `path.isAbsolute(p)`: the path begins at a root, so it is not from the folder it is named in
pub fn is_absolute(p: &str) -> bool {
    HERE.root(&HERE.slashed(p)) > 0
}

/// `path.normalize(p)`
pub fn normalize(p: &str) -> String {
    HERE.normalize(p)
}

/// `path.join(...parts)`
pub fn join(parts: &[&str]) -> String {
    HERE.join(parts)
}

/// `path.join(a, b)`
pub fn join2(a: &str, b: &str) -> String {
    join(&[a, b])
}

/// the working directory, as `process.cwd()` gives it
pub fn cwd() -> String {
    std::env::current_dir().map(|p| slashed(&p.to_string_lossy()).into_owned()).unwrap_or_else(|_| "/".to_string())
}

/// `path.resolve(...parts)` from the working directory
pub fn resolve(parts: &[&str]) -> String {
    HERE.resolve(parts, cwd)
}

/// `path.resolve(p)`
pub fn resolve1(p: &str) -> String {
    resolve(&[p])
}

/// `path.relative(from, to)`
pub fn relative(from: &str, to: &str) -> String {
    HERE.relative(&resolve1(from), &resolve1(to))
}

/// `path.dirname(p)`
pub fn dirname(p: &str) -> String {
    HERE.dirname(p)
}

/// `path.basename(p)`
pub fn basename(p: &str) -> String {
    HERE.basename(p)
}

/// `path.extname(p)`
pub fn extname(p: &str) -> String {
    let base = basename(p);
    match base.rfind('.') {
        None | Some(0) => String::new(),
        Some(i) => base[i..].to_string(),
    }
}

/// `path.sep`
pub const SEP: &str = "/";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_node_path_posix() {
        assert_eq!(join(&["a", "b/../c", "d/"]), "a/c/d/");
        assert_eq!(join(&["", ""]), ".");
        assert_eq!(join(&["/a", "../.."]), "/");
        assert_eq!(join(&["..", "x"]), "../x");
        assert_eq!(normalize("./a//b/."), "a/b");
        assert_eq!(resolve(&["/a/b", "../c"]), "/a/c");
        assert_eq!(resolve(&["/a/b/", "/x", "y"]), "/x/y");
        assert_eq!(relative("/a/b/c", "/a/d"), "../../d");
        assert_eq!(relative("/a", "/a"), "");
        assert_eq!(relative("/a", "/a/b/c"), "b/c");
        assert_eq!(dirname("/a/b/"), "/a");
        assert_eq!(dirname("a"), ".");
        assert_eq!(dirname("/a"), "/");
        assert_eq!(basename("/a/b.yaml"), "b.yaml");
        assert_eq!(extname("x/flow.yaml"), ".yaml");
        assert_eq!(extname(".env"), "");
    }

    #[test]
    fn a_name_keeps_its_backslash_and_colon_where_they_are_letters() {
        let posix = Style::Posix;
        assert_eq!(posix.normalize("a\\b/../D:/c"), "D:/c");
        assert_eq!(posix.resolve(&["D:\\shop"], || "/home".to_string()), "/home/D:\\shop");
        assert_eq!(posix.basename("/a/b\\c.yaml"), "b\\c.yaml");
        assert_eq!(posix.normalize("//server/share"), "/server/share");
    }

    #[test]
    fn a_windows_path_begins_at_its_drive_or_share() {
        let windows = Style::Windows;
        let from = |parts: &[&str]| windows.resolve(parts, || "C:\\work\\repo".to_string());
        for (parts, resolved) in [
            (&["d:\\shop\\graphs\\..\\pay"][..], "D:/shop/pay"),
            (&["D:/shop/", "flow.yaml"], "D:/shop/flow.yaml"),
            (&["graphs\\pay"], "C:/work/repo/graphs/pay"),
            (&[], "C:/work/repo"),
            (&["D:/shop", "/pay"], "D:/pay"),
            (&["/pay"], "C:/pay"),
            (&["C:/a", "D:/b", "c"], "D:/b/c"),
            (&["D:/.."], "D:/"),
            (&["\\\\?\\D:\\shop"], "D:/shop"),
            (&["\\\\?\\UNC\\server\\share\\shop"], "//server/share/shop"),
            (&["\\\\server\\share\\..\\..\\shop"], "//server/share/shop"),
            (&["\\\\server\\share", "shop"], "//server/share/shop"),
        ] {
            assert_eq!(from(parts), resolved, "{parts:?}");
        }
        for (path, is) in [("D:\\a", true), ("//server/share", true), ("/a", false), ("D:a", false), ("a/b", false)] {
            assert_eq!(windows.is_whole(&windows.slashed(path)), is, "{path}");
        }
        assert_eq!(windows.normalize("d:\\a\\.\\b\\"), "D:/a/b/");
        assert_eq!(windows.normalize("a\\..\\..\\b"), "../b");
        assert_eq!(windows.join(&["D:/", "a"]), "D:/a");
        assert_eq!(windows.join(&["/", "a/b"]), "/a/b");
        assert_eq!(windows.join(&["", ""]), ".");
        assert_eq!(windows.relative("D:/a/b", "D:/a/c/d"), "../c/d");
        assert_eq!(windows.relative("D:/", "D:/a"), "a");
        assert_eq!(windows.relative("C:/a", "D:/a"), "D:/a");
        for (path, folder, name) in [
            ("D:\\a\\flow.yaml", "D:/a", "flow.yaml"),
            ("D:/a", "D:/", "a"),
            ("D:/", "D:/", ""),
            ("//server/share/a", "//server/share/", "a"),
            ("graphs\\flow.yaml", "graphs", "flow.yaml"),
            ("flow.yaml", ".", "flow.yaml"),
        ] {
            assert_eq!((windows.dirname(path).as_str(), windows.basename(path).as_str()), (folder, name), "{path}");
        }
    }
}
