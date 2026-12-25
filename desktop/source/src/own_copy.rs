//! A folder's own copy of delurio: the npm package installed in it, of the version it pins, and the Node that runs it
//! (F(desktop.local.edit) `ownCopy`). It is found by reading alone. To run it is to run the folder's code, so whoever
//! does asks the person first.

use std::ffi::OsStr;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use delurio_core::config;

use crate::git::on_path;

/// The package, from the folder it is installed in.
const PACKAGE: &str = "node_modules/@delurio/cli";

/// What is read of a package's manifest at most. delurio's own is under 4 KB.
const LARGEST: u64 = 1024 * 1024;

/// A copy that can be run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnCopy {
    version: String,
    folder: String,
    script: String,
    node: PathBuf,
}

impl OwnCopy {
    /// Finds the copy of `version` that is installed in the folder, or in one above it up to its repository's root, and
    /// Node on `path`. In no repository, no folder above the one that pins is looked in: it may be anybody's.
    #[must_use]
    pub fn find(folder: &Path, version: &str, path: Option<&OsStr>) -> Option<Self> {
        let folder = fs::canonicalize(folder).ok()?;
        let (at, script) = reach(&folder).find_map(|at| Some((at, script_of(at, version)?)))?;
        let node = on_path("node", path).next()?;
        Some(Self { version: version.to_owned(), folder: at.to_str()?.to_owned(), script, node })
    }

    /// The version it is of.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// The folder it is installed in, whose code it is, with no link in its path: what the person trusts.
    #[must_use]
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// The Node that runs it.
    #[must_use]
    pub fn node(&self) -> &Path {
        &self.node
    }

    /// Its command line, which Node is given.
    #[must_use]
    pub fn script(&self) -> &str {
        &self.script
    }
}

/// The folder and those above it that its packages may be installed in, the nearest first.
fn reach(folder: &Path) -> impl Iterator<Item = &Path> {
    let repository = folder.ancestors().position(|at| at.join(".git").exists());
    let pinned = || {
        let file = config::find(folder.to_str()?)?;
        folder.ancestors().position(|at| Path::new(&file).parent() == Some(at))
    };
    folder.ancestors().take(repository.or_else(pinned).unwrap_or(0) + 1)
}

/// The command line of the package in a folder, when that is of this version.
fn script_of(folder: &Path, version: &str) -> Option<String> {
    let package = folder.join(PACKAGE);
    let manifest = package.join("package.json");
    // a pipe or a device in its place would never end
    if !fs::metadata(&manifest).ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    fs::File::open(&manifest).ok()?.take(LARGEST).read_to_string(&mut text).ok()?;
    let manifest: serde_json::Value = serde_json::from_str(&text).ok()?;
    if manifest["version"] != version {
        return None;
    }
    let bin = &manifest["bin"];
    let script = package.join(bin.as_str().or_else(|| bin["delurio"].as_str())?);
    script.is_file().then(|| script.to_str().map(str::to_owned))?
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    /// A folder with these files in it, and a `node` in its `bin`.
    fn folder(files: &[(&str, &str)]) -> std::io::Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        for (path, text) in files.iter().chain(&[("bin/node", "")]) {
            let file = dir.path().join(path);
            fs::create_dir_all(file.parent().unwrap_or(dir.path()))?;
            fs::write(file, text)?;
        }
        fs::set_permissions(dir.path().join("bin/node"), fs::Permissions::from_mode(0o755))?;
        Ok(dir)
    }

    fn find(dir: &tempfile::TempDir, at: &str, version: &str) -> Option<OwnCopy> {
        OwnCopy::find(&dir.path().join(at), version, Some(dir.path().join("bin").as_os_str()))
    }

    const COPY: (&str, &str) = (
        "shop/node_modules/@delurio/cli/package.json",
        r#"{ "version": "0.10.0", "bin": { "delurio": "dist/cli.js" } }"#,
    );
    const SCRIPT: (&str, &str) = ("shop/node_modules/@delurio/cli/dist/cli.js", "");

    #[test]
    fn the_pinned_version_is_found_up_to_the_repositorys_root() -> Outcome {
        let dir = folder(&[COPY, SCRIPT, ("shop/.git/HEAD", ""), ("shop/apps/pay/delurio.yaml", "delurio: 0.10.0\n")])?;
        let shop = fs::canonicalize(dir.path().join("shop"))?;
        for at in ["shop", "shop/apps/pay"] {
            let copy = find(&dir, at, "0.10.0").ok_or(at)?;
            assert_eq!(Path::new(copy.folder()), shop, "{at}");
            assert_eq!(Path::new(copy.script()), shop.join("node_modules/@delurio/cli/dist/cli.js"));
            assert_eq!(copy.node(), dir.path().join("bin/node"));
        }
        assert_eq!(find(&dir, "shop", "0.10.1"), None, "another version is no copy of the pinned one");
        assert_eq!(OwnCopy::find(&shop, "0.10.0", None), None, "it needs Node");

        // a repository within it is held to nothing of it
        fs::create_dir_all(shop.join("vendor/other/.git"))?;
        assert_eq!(find(&dir, "shop/vendor/other", "0.10.0"), None);
        Ok(())
    }

    #[test]
    fn in_no_repository_nothing_above_the_pin_is_looked_in() -> Outcome {
        let dir = folder(&[COPY, SCRIPT, ("shop/graphs/flow.yaml", "")])?;
        assert_eq!(find(&dir, "shop/graphs", "0.10.0"), None, "a folder above may be anybody's");
        fs::write(dir.path().join("shop/delurio.yaml"), "delurio: 0.10.0\n")?;
        assert!(find(&dir, "shop/graphs", "0.10.0").is_some());
        Ok(())
    }

    #[test]
    fn a_package_that_is_not_whole_is_no_copy() -> Outcome {
        let is_found = |files: &[(&str, &str)]| folder(files).map(|dir| find(&dir, "shop", "0.10.0").is_some());
        assert!(is_found(&[COPY, SCRIPT])?);
        assert!(is_found(&[(COPY.0, r#"{ "version": "0.10.0", "bin": "dist/cli.js" }"#), SCRIPT])?);
        assert!(!is_found(&[COPY])?, "its command line is not there");
        for manifest in ["", "{", "[]", r#"{ "version": "0.10.0" }"#, r#"{ "bin": "dist/cli.js" }"#] {
            assert!(!is_found(&[(COPY.0, manifest), SCRIPT])?, "{manifest}");
        }

        // one that never ends is not read
        let dir = folder(&[SCRIPT])?;
        std::os::unix::fs::symlink("/dev/zero", dir.path().join(COPY.0))?;
        assert_eq!(find(&dir, "shop", "0.10.0"), None);
        Ok(())
    }
}
