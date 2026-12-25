//! The user's cache of delurio's releases: where the binary of a pinned release is kept once it was fetched and checked
//! against its release. The CLI, which fetches one, and the desktop editor, which runs one, keep it in the same place.

use std::path::Path;

use crate::config;
use crate::nodepath::{join2, resolve1};

/// the first release with a binary of its own to fetch: those before it are on npm alone
pub const FETCHED_SINCE: (u64, u64, u64) = (0, 11, 0);

/// the first release that reads the project's file; an older one is given its settings as flags
pub const READS_FILE_SINCE: (u64, u64, u64) = (0, 27, 0);

/// the first release with a language server, `delurio lsp`
pub const LSP_SINCE: (u64, u64, u64) = (0, 28, 0);

/// what a binary's name ends with
pub const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

/// where the releases are: each release's assets under `v<version>/`. A mirror has the same layout, at an HTTPS address
/// or in a folder.
pub const RELEASES: &str = "https://github.com/delurio-labs/delurio/releases/download";

/// the asset of a release that has the checksums of the others
pub const SUMS: &str = "SHA256SUMS";

/// the asset of a release that says which workflow built the binaries, and at which tag: a Sigstore bundle
pub const ATTESTATION: &str = "attestation.sigstore.json";

/// the last release with no [`ATTESTATION`]: every later one has it, and one that does not is not delurio's
pub const LAST_UNATTESTED: (u64, u64, u64) = (0, 29, 0);

/// the platform of this build, as the release names its binary (`delurio-v<version>-<platform>`), the npm package's
/// platform packages alike; None where no release carries one
pub const PLATFORM: Option<&str> = if cfg!(all(target_os = "linux", target_arch = "x86_64", target_env = "musl")) {
    Some("linux-x64-musl")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("linux-x64-gnu")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64", target_env = "musl")) {
    Some("linux-arm64-musl")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("linux-arm64-gnu")
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("darwin-arm64")
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some("win32-x64-msvc")
} else {
    None
};

/// the asset that is a release's binary for this platform; None where no release carries one
pub fn asset(version: &str) -> Option<String> {
    PLATFORM.map(|platform| format!("delurio-v{version}-{platform}{EXE}"))
}

/// where a release's asset is: an HTTPS address, or a file of a mirror that is a folder
pub fn asset_at(base: &str, version: &str, asset: &str) -> String {
    format!("{}/v{version}/{asset}", base.trim_end_matches('/'))
}

/// whether a release of this version has its [`ATTESTATION`]
pub fn is_attested(version: &str) -> bool {
    config::numbers(version).is_none_or(|numbers| numbers > LAST_UNATTESTED)
}

/// the checksum SHA256SUMS gives the asset (`<hex>  <name>`, or `<hex> *<name>`)
pub fn checksum_in(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hex, name) = l.trim_end().split_once(' ')?;
        (name.trim_start().trim_start_matches('*') == asset).then(|| hex.to_ascii_lowercase())
    })
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_as_sha256sum_writes_them() {
        let sums = "AB12  delurio-v0.27.0-linux-x64-gnu\ncd34 *delurio-v0.27.0-win32-x64-msvc.exe\n";
        assert_eq!(checksum_in(sums, "delurio-v0.27.0-linux-x64-gnu").as_deref(), Some("ab12"));
        assert_eq!(checksum_in(sums, "delurio-v0.27.0-win32-x64-msvc.exe").as_deref(), Some("cd34"));
        assert_eq!(checksum_in(sums, "delurio-v0.27.0-darwin-arm64"), None);
    }

    #[test]
    fn every_release_after_the_last_unattested_is_attested() {
        for (version, attested) in
            [("0.11.0", false), ("0.29.0", false), ("0.29.1", true), ("0.30.0", true), ("1.0.0", true), ("next", true)]
        {
            assert_eq!(is_attested(version), attested, "{version}");
        }
    }

    #[test]
    fn an_asset_is_under_its_version() {
        assert_eq!(
            asset_at("https://mirror.example/delurio/", "0.27.0", SUMS),
            "https://mirror.example/delurio/v0.27.0/SHA256SUMS"
        );
    }
}
