//! Which version of delurio a folder's files are pinned to: each by the nearest `delurio.yaml` at or above it, up to its
//! repository's root (SPEC.md §14; F(desktop.local.edit) `readingPin`). A folder may hold several, a package's its own.
//! They are read as data, and nothing of the folder runs.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use delurio_core::config;
use delurio_core::sources::{self, Overlay, Sources};

use crate::{Place, watch};

/// What is pinned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pin {
    /// This version, exactly.
    Version(String),
    /// None: no `delurio.yaml` up to the repository's root.
    None,
    /// Not known: the `delurio.yaml` cannot be read.
    Broken,
}

/// The pins of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pins {
    /// Each folder a pin is for, by its path from the folder, with `/` between its parts. The folder's own is empty.
    folders: BTreeMap<String, Pin>,
    /// The folders above this one its own pin is looked for in, the nearest first.
    above: Vec<PathBuf>,
}

impl Pins {
    /// Reads the pins of the folder and of all within it, the folders a [`Watch`](crate::Watch) leaves out aside.
    /// `edited` is what editors hold of files, by their paths from the folder: it is read in place of what is on disk.
    #[must_use]
    pub fn read<'a>(place: &Place, edited: impl IntoIterator<Item = (&'a str, String)>) -> Self {
        let mut over = Overlay::on_disk();
        let mut starts = vec![String::new()];
        for (path, text) in edited {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            if name == config::FILE {
                over.put(&utf8(&place.path().join(path)), text);
                starts.push(folder.to_owned());
            }
        }
        find_within(&place.path, String::new(), &mut starts);
        let over: Arc<dyn Sources> = Arc::new(over);
        let folders = sources::reading(over, || {
            let pin = |folder: String| {
                let pin = pin_of(&utf8(&place.path.join(&folder)));
                (folder, pin)
            };
            starts.into_iter().map(pin).collect()
        });
        Self { folders, above: above(&place.path) }
    }

    /// What [`Self::of`] tells of one file as it is on disk, without a look at the rest of the folder.
    #[must_use]
    pub fn of_file(place: &Place, file: &str) -> (String, Pin) {
        let mut at = file;
        loop {
            at = at.rsplit_once('/').map_or("", |(folder, _)| folder);
            let folder = place.path.join(at);
            if at.is_empty() || [".git", config::FILE].iter().any(|name| folder.join(name).exists()) {
                return (at.to_owned(), pin_of(&utf8(&folder)));
            }
        }
    }

    /// The folder whose pin a file is held to, by its path from this one, and that pin.
    #[must_use]
    pub fn of(&self, file: &str) -> (&str, &Pin) {
        let mut at = file;
        loop {
            at = at.rsplit_once('/').map_or("", |(folder, _)| folder);
            if let Some((folder, pin)) = self.folders.get_key_value(at) {
                return (folder, pin);
            }
            if at.is_empty() {
                // the folder's own is always there
                return ("", &Pin::None);
            }
        }
    }

    /// The pin that is for a folder, given by its path from this one, when one is.
    #[must_use]
    pub fn at(&self, folder: &str) -> Option<&Pin> {
        self.folders.get(folder)
    }

    /// Every folder a pin is for, by its path from this one, and that pin.
    pub fn all(&self) -> impl Iterator<Item = (&str, &Pin)> {
        self.folders.iter().map(|(folder, pin)| (folder.as_str(), pin))
    }

    /// The folders above this one its pin may come from, the nearest first: up to its repository's root. None when it is
    /// in no repository and nothing above it pins a version.
    #[must_use]
    pub fn above(&self) -> &[PathBuf] {
        &self.above
    }

    /// Whether a pin may be another once these changed on disk, as a [`Watch`](crate::Watch) names them.
    #[must_use]
    pub fn may_change(&self, place: &Place, changed: &[PathBuf]) -> bool {
        changed.iter().any(|path| {
            if path.file_name().is_some_and(|name| name == config::FILE || name == ".git") {
                return true;
            }
            // git's own files hold none; a folder that came or went may
            !path.iter().any(|name| name == ".git")
                && (path.is_dir()
                    || !path.exists()
                        && place
                            .name_of(path)
                            .is_some_and(|gone| self.folders.keys().any(|folder| Path::new(folder).starts_with(&gone))))
        })
    }
}

/// Adds the folders within this one that hold a `delurio.yaml`, or are a repository of their own.
fn find_within(folder: &Path, name: String, found: &mut Vec<String>) {
    let mut folders = vec![(folder.to_owned(), name)];
    while let Some((folder, name)) = folders.pop() {
        if watch::is_left_out(&folder) {
            continue;
        }
        let mut pins = false;
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            // one whose name is not valid Unicode holds no file the editor can open
            let Ok(own) = entry.file_name().into_string() else { continue };
            pins |= own == ".git" || own == config::FILE;
            if is_folder {
                let name = if name.is_empty() { own } else { format!("{name}/{own}") };
                folders.push((entry.path(), name));
            }
        }
        if pins {
            found.push(name);
        }
    }
}

fn pin_of(folder: &str) -> Pin {
    let Some(file) = config::find(folder) else { return Pin::None };
    config::read(&file).map_or(Pin::Broken, |config| Pin::Version(config.version))
}

fn above(folder: &Path) -> Vec<PathBuf> {
    if folder.join(".git").exists() {
        return Vec::new();
    }
    let folders: Vec<_> = folder.ancestors().skip(1).map(Path::to_owned).collect();
    let holds = |name: &str| folders.iter().position(|folder| folder.join(name).exists());
    let last = holds(".git").or_else(|| holds(config::FILE));
    last.map_or_else(Vec::new, |last| folders[..=last].to_vec())
}

/// A path as the checker writes it. That of a [`Place`] is valid Unicode.
fn utf8(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    /// Makes these files, and opens the folder `at` among them.
    fn folder(at: &str, files: &[(&str, &str)]) -> Result<(tempfile::TempDir, Place), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        for (path, text) in files {
            let file = dir.path().join(path);
            fs::create_dir_all(file.parent().ok_or("it is in the folder")?)?;
            fs::write(file, text)?;
        }
        let place = Place::of(&dir.path().join(at))?;
        Ok((dir, place))
    }

    fn version(version: &str) -> Pin {
        Pin::Version(version.to_owned())
    }

    const NOTHING: [(&str, String); 0] = [];

    #[test]
    fn a_file_is_held_to_the_nearest_pin() -> Outcome {
        let (_dir, place) = folder(
            "shop",
            &[
                ("shop/.git/HEAD", ""),
                ("shop/delurio.yaml", "delurio: 0.29.0\n"),
                ("shop/apps/ödeme/delurio.yaml", "delurio: 0.28.0\n"),
                ("shop/apps/ödeme/graphs/pay/flow.yaml", ""),
                ("shop/apps/broken/delurio.yaml", "delurio: ^0.28.0\n"),
                ("shop/vendor/other/.git", "gitdir: elsewhere\n"),
                ("shop/node_modules/a/delurio.yaml", "delurio: 0.1.0\n"),
            ],
        )?;
        let pins = Pins::read(&place, NOTHING);
        assert_eq!(pins.of("graphs/order/flow.yaml"), ("", &version("0.29.0")));
        assert_eq!(pins.of("apps/flow.yaml"), ("", &version("0.29.0")));
        assert_eq!(pins.of("apps/ödeme/graphs/pay/flow.yaml"), ("apps/ödeme", &version("0.28.0")));
        assert_eq!(pins.of("apps/ödeme/delurio.yaml"), ("apps/ödeme", &version("0.28.0")));
        assert_eq!(pins.of("apps/ödeme-2/flow.yaml"), ("", &version("0.29.0")));
        for file in ["graphs/order/flow.yaml", "apps/ödeme/graphs/pay/flow.yaml", "apps/broken/a", "vendor/other/a"] {
            let (folder, pin) = Pins::of_file(&place, file);
            assert_eq!((folder.as_str(), &pin), pins.of(file), "{file}");
        }
        assert_eq!(pins.of("apps/broken/flow.yaml"), ("apps/broken", &Pin::Broken));
        // a repository within this one is held to nothing of it
        assert_eq!(pins.of("vendor/other/flow.yaml"), ("vendor/other", &Pin::None));
        assert_eq!(pins.of("node_modules/a/flow.yaml"), ("", &version("0.29.0")));
        assert_eq!(pins.above(), <[PathBuf; 0]>::default());
        Ok(())
    }

    #[test]
    fn a_folder_in_a_repository_is_held_to_the_pin_above_it() -> Outcome {
        let files = [
            ("delurio.yaml", "delurio: 0.1.0\n"),
            ("shop/.git/HEAD", ""),
            ("shop/delurio.yaml", "delurio: 0.28.0\n"),
            ("shop/apps/graphs/flow.yaml", ""),
        ];
        let (dir, place) = folder("shop/apps/graphs", &files)?;
        let pins = Pins::read(&place, NOTHING);
        assert_eq!(pins.of("flow.yaml"), ("", &version("0.28.0")));
        assert_eq!(pins.above(), [dir.path().join("shop/apps"), dir.path().join("shop")]);

        // none is looked for past the repository's root
        fs::remove_file(dir.path().join("shop/delurio.yaml"))?;
        assert_eq!(Pins::read(&place, NOTHING).of("flow.yaml"), ("", &Pin::None));
        Ok(())
    }

    #[test]
    fn a_pin_is_read_as_it_is_edited() -> Outcome {
        let (_dir, place) = folder("shop", &[("shop/.git/HEAD", ""), ("shop/delurio.yaml", "delurio: 0.29.0\n")])?;
        let edited = [
            ("delurio.yaml", "delurio: 0.28.0\n".to_owned()),
            ("yeni/delurio.yaml", "delurio: 0.27.0\n".to_owned()),
            ("flow.yaml", "delurio: 0.1.0\n".to_owned()),
        ];
        let pins = Pins::read(&place, edited);
        assert_eq!(pins.of("flow.yaml"), ("", &version("0.28.0")));
        assert_eq!(pins.of("yeni/flow.yaml"), ("yeni", &version("0.27.0")));
        Ok(())
    }

    #[test]
    fn a_pin_file_that_nests_deep_is_broken_or_read_and_ends_nothing() -> Outcome {
        let nested = |levels: usize| format!("delurio: 0.29.0\na: {}{}\n", "[".repeat(levels), "]".repeat(levels));
        let (_dir, place) = folder(
            "shop",
            &[
                ("shop/.git/HEAD", ""),
                ("shop/delurio.yaml", &nested(999)),
                ("shop/deeper/delurio.yaml", &nested(200_000)),
            ],
        )?;
        // as small a stack as a pool's thread has on any system
        let asking = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || Pins::read(&place, NOTHING))?;
        let pins = asking.join().map_err(|_| "it panicked")?;
        assert_eq!(pins.of("flow.yaml"), ("", &version("0.29.0")));
        assert_eq!(pins.of("deeper/flow.yaml"), ("deeper", &Pin::Broken));
        Ok(())
    }

    #[test]
    fn only_what_may_hold_a_pin_has_them_read_again() -> Outcome {
        let files = [("shop/.git/HEAD", ""), ("shop/a/b/delurio.yaml", "delurio: 0.28.0\n"), ("shop/c/flow.yaml", "")];
        let (dir, place) = folder("shop", &files)?;
        let pins = Pins::read(&place, NOTHING);
        let may_change = |path: &str| pins.may_change(&place, &[place.real.join(path)]);
        assert!(may_change("a/b/delurio.yaml") && may_change("new/delurio.yaml") && may_change("c/.git"));
        assert!(may_change("c"), "a folder that came may hold one");
        assert!(!may_change("c/flow.yaml") && !may_change("c/gone.yaml") && !may_change(".git/refs"));
        assert!(!may_change("gone"), "it held none");
        fs::remove_dir_all(dir.path().join("shop/a"))?;
        assert!(may_change("a"), "it held one");
        Ok(())
    }
}
