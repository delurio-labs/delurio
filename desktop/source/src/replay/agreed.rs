//! What the person agreed that replays of a folder may do on this computer, with the project and the start command they
//! gave for it. It is kept with the app's own state, never in the folder, where a pull could write it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::Act;
use crate::save;

/// The form of the file. One that says a later one is left alone, and agrees to nothing.
const VERSION: u32 = 1;

/// What is kept of one folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Agreed {
    runs: BTreeSet<String>,
    reaches: BTreeSet<String>,
    reads: BTreeSet<String>,
    /// The project's id on delurio.
    pub project: String,
    /// The command that starts the app, or nothing.
    pub start: String,
}

impl Agreed {
    /// Whether they agreed to this, as it was told.
    #[must_use]
    pub fn has(&self, act: &Act) -> bool {
        match act {
            Act::Runs(what) => self.runs.contains(what),
            Act::Reaches(what) => self.reaches.contains(what),
            Act::Reads(what) => self.reads.contains(what),
        }
    }

    /// Adds what they agreed to now to what they did before.
    pub fn add(&mut self, acts: impl IntoIterator<Item = Act>) {
        for act in acts {
            match act {
                Act::Runs(what) => self.runs.insert(what),
                Act::Reaches(what) => self.reaches.insert(what),
                Act::Reads(what) => self.reads.insert(what),
            };
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Kept {
    version: u32,
    folders: BTreeMap<String, Agreed>,
}

/// The file that keeps it, by each folder's whole path.
#[derive(Clone, Debug)]
pub struct AgreedFile(PathBuf);

impl AgreedFile {
    /// The file at `path`, which need not be there.
    #[must_use]
    pub fn at(path: PathBuf) -> Self {
        Self(path)
    }

    /// Everything that is kept. Of a file that cannot be read that is nothing: the person is then asked again.
    #[must_use]
    pub fn read(&self) -> BTreeMap<String, Agreed> {
        self.kept().map_or_default(|kept| kept.folders)
    }

    fn kept(&self) -> io::Result<Kept> {
        let bytes = match fs::read(&self.0) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Kept { version: VERSION, folders: BTreeMap::new() });
            }
            Err(error) => return Err(error),
        };
        let version: Option<Version> = serde_json::from_slice(&bytes).ok();
        if version.is_some_and(|Version { version }| version > VERSION) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        // one that is broken has nothing to keep
        Ok(serde_json::from_slice(&bytes).unwrap_or(Kept { version: VERSION, folders: BTreeMap::new() }))
    }

    /// Keeps this of a folder, or forgets the folder with none.
    ///
    /// # Errors
    ///
    /// The system's error when the file cannot be read or written, and [`Unsupported`](io::ErrorKind::Unsupported) when
    /// a later version of the app wrote it.
    pub fn put(&self, folder: &str, agreed: Option<Agreed>) -> io::Result<()> {
        let mut kept = self.kept()?;
        match agreed {
            Some(agreed) => _ = kept.folders.insert(folder.to_owned(), agreed),
            None => _ = kept.folders.remove(folder),
        }
        save::create_private(self.0.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        save::put(&self.0, &serde_json::to_vec(&kept)?)
    }
}

#[derive(Deserialize)]
struct Version {
    version: u32,
}

/// The id of the project that is meant: the id itself, or the address of any of the project's pages in the panel.
#[must_use]
pub fn project_in(given: &str) -> Option<String> {
    let given = given.trim();
    let id = match given.split_once("://") {
        Some(("http" | "https", rest)) => {
            let path = rest.split(['?', '#']).next().unwrap_or_default();
            let parts: Vec<&str> = path.split('/').skip(1).collect();
            // a workspace may be called `p` too
            parts.windows(2).find(|pair| pair[0] == "p" && is_id(pair[1]))?[1]
        }
        Some(_) => return None,
        None => given,
    };
    is_id(id).then(|| id.to_lowercase())
}

fn is_id(given: &str) -> bool {
    let is_hex = given.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
    is_hex && given.split('-').map(str::len).eq([8, 4, 4, 4, 12])
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0b9f8f0e-52b1-4b2c-9d3e-0a1b2c3d4e5f";

    #[test]
    fn a_project_is_its_id_or_an_address_of_it() {
        for given in [
            ID.to_owned(),
            format!("  {}\n", ID.to_uppercase()),
            format!("https://app.delur.io/w/shop/p/{ID}"),
            format!("https://app.delur.io/w/p/p/{ID}/flows/shop.pay?tab=a#b"),
        ] {
            assert_eq!(project_in(&given).as_deref(), Some(ID), "{given}");
        }
        for given in [
            "",
            "shop",
            "--pictures",
            "https://app.delur.io/w/shop",
            "https://app.delur.io/w/shop/p/",
            "https://app.delur.io/w/shop/p/--start=x",
            "javascript://x/p/0b9f8f0e-52b1-4b2c-9d3e-0a1b2c3d4e5f",
            "0b9f8f0e52b14b2c9d3e0a1b2c3d4e5f",
        ] {
            assert_eq!(project_in(given), None, "{given}");
        }
    }

    #[test]
    fn what_was_agreed_to_is_kept_for_its_folder_alone() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("delurio/replays.json");
        let (run, open) = (Act::Runs("make seed".into()), Act::Reaches("make seed".into()));
        let mut agreed = Agreed { project: ID.into(), ..Agreed::default() };
        agreed.add([run.clone()]);
        AgreedFile::at(path.clone()).put("/shop", Some(agreed.clone()))?;
        // the app started again
        let file = AgreedFile::at(path.clone());
        let kept = file.read();
        assert_eq!(kept, BTreeMap::from([("/shop".to_owned(), agreed.clone())]));
        // the same words of another kind were not agreed to
        assert!(kept["/shop"].has(&run) && !kept["/shop"].has(&open));

        agreed.add([open.clone()]);
        file.put("/shop", Some(agreed))?;
        assert!(file.read()["/shop"].has(&run) && file.read()["/shop"].has(&open));
        file.put("/shop", None)?;
        assert!(file.read().is_empty());
        Ok(())
    }

    #[test]
    fn a_file_that_cannot_be_read_agrees_to_nothing() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("replays.json");
        let file = AgreedFile::at(path.clone());
        fs::write(&path, "{")?;
        assert!(file.read().is_empty());
        let later = r#"{"version":2,"folders":{"/shop":{"runs":["a"]}}}"#;
        fs::write(&path, later)?;
        assert!(file.read().is_empty());
        let refused = file.put("/shop", None).map_err(|error| error.kind());
        assert_eq!(refused, Err(io::ErrorKind::Unsupported));
        assert_eq!(fs::read_to_string(&path)?, later);
        Ok(())
    }
}
