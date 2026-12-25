//! The user's cache of delurio's releases: where the binary of a pinned release is kept once it was fetched and checked
//! against its release. The CLI, which fetches one, and the desktop editor, which runs one, keep it in the same place.

use std::path::Path;

use crate::nodepath::{join2, resolve1};

/// the first release with a binary of its own to fetch: those before it are on npm alone
pub const FETCHED_SINCE: (u64, u64, u64) = (0, 11, 0);

/// the first release that reads the project's file; an older one is given its settings as flags
pub const READS_FILE_SINCE: (u64, u64, u64) = (0, 27, 0);

/// the first release with a language server, `delurio lsp`
pub const LSP_SINCE: (u64, u64, u64) = (0, 28, 0);

/// what a binary's name ends with
pub const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

/// The user's cache of releases: `DELURIO_CACHE`, else `$XDG_CACHE_HOME/delurio` (`~/.cache/delurio`),
/// `~/Library/Caches/delurio` on macOS, `%LOCALAPPDATA%\delurio` on Windows.
pub fn cache_root() -> Option<String> {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if let Some(c) = env("DELURIO_CACHE") {
        return Some(resolve1(&c));
    }
    if cfg!(windows) {
        return env("LOCALAPPDATA").map(|d| join2(&d, "delurio"));
    }
    if cfg!(target_os = "macos") {
        return env("HOME").map(|h| join2(&h, "Library/Caches/delurio"));
    }
    env("XDG_CACHE_HOME").or_else(|| env("HOME").map(|h| join2(&h, ".cache"))).map(|c| join2(&c, "delurio"))
}

/// the folder a release is kept in
pub fn release_dir(cache: &str, version: &str) -> String {
    join2(cache, &format!("cli/{version}"))
}

/// a release's binary in the folder it is kept in, there or not
pub fn binary_in(dir: &str) -> String {
    join2(dir, &format!("delurio{EXE}"))
}

/// the release's binary, where the cache keeps it
pub fn kept(cache: &str, version: &str) -> Option<String> {
    Some(binary_in(&release_dir(cache, version))).filter(|binary| Path::new(binary).is_file())
}
