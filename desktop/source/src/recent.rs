//! The folders the person opened before, newest first, and the repository each one is in: what the start window lists.
//! They are kept in one file outside every folder, with what git last said of them, so that a folder that is gone still
//! stands in its repository's group.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::git::{Head, Repository};
use crate::{Place, save};

/// The folders opened before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recents {
    /// The newest first.
    folders: Vec<Recent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Recent {
    /// As the person last asked for it, absolute.
    path: PathBuf,
    /// With every link followed: what tells one folder from another.
    real: PathBuf,
    within: Option<Within>,
}

/// The worktree a folder is in, or is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Within {
    /// The worktree's folder, with every link followed.
    worktree: PathBuf,
    /// Its branch, or a commit's first characters when it is on none.
    branch: String,
    /// The repository's main folder. A bare repository has none.
    main: Option<PathBuf>,
}

/// What a row of the list stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A repository's main folder, by its name.
    Repository(String),
    /// One of its worktrees, by its branch.
    Worktree(String),
    /// Any other folder, by its name.
    Loose(String),
}

/// A row of the list. Each opens its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What it stands for.
    pub kind: Kind,
    /// The folder.
    pub path: PathBuf,
    /// Whether it is under the repository's row before it.
    pub is_nested: bool,
}

/// What git said of folders, for [`Recents::take`].
#[derive(Debug)]
pub struct Looked(Vec<(PathBuf, Option<Within>)>);

impl Recents {
    /// Puts a folder that opened first.
    pub fn add(&mut self, place: &Place) {
        let before = self.folders.iter().position(|folder| place.is_at(&folder.real));
        let within = before.and_then(|at| self.folders.remove(at).within);
        self.folders.insert(0, Recent { path: place.path().to_owned(), real: place.real.clone(), within });
    }

    /// Takes a folder off, by the path its row has. A repository's row goes with it, and its worktrees stay.
    pub fn remove(&mut self, path: &Path) {
        let real = self.folders.iter().find(|folder| folder.path == path).map(|folder| folder.real.clone());
        self.folders.retain(|folder| folder.path != path);
        for within in self.folders.iter_mut().filter_map(|folder| folder.within.as_mut()) {
            if within.main.as_deref().is_some_and(|main| plain(main) == path || Some(main) == real.as_deref()) {
                within.main = None;
            }
        }
    }

    /// The list: a group stands where its newest folder does, and the newest is first in it. A repository's main folder
    /// heads its group, opened before or not.
    #[must_use]
    pub fn rows(&self) -> Vec<Row> {
        let mut groups: Vec<(Option<&Path>, Vec<Row>)> = Vec::new();
        for folder in &self.folders {
            let main = folder.within.as_ref().and_then(|within| within.main.as_deref());
            let at = groups.iter().position(|(of, _)| main.is_some() && *of == main).unwrap_or_else(|| {
                let head =
                    main.map(|main| Row { kind: Kind::Repository(name(main)), path: plain(main), is_nested: false });
                groups.push((main, head.into_iter().collect()));
                groups.len() - 1
            });
            let rows = &mut groups[at].1;
            if main == Some(&folder.real) {
                // the path the person knows it by
                rows[0].path.clone_from(&folder.path);
                continue;
            }
            let kind = match &folder.within {
                Some(within) if within.worktree == folder.real => Kind::Worktree(within.branch.clone()),
                _ => Kind::Loose(name(&folder.path)),
            };
            rows.push(Row { kind, path: folder.path.clone(), is_nested: main.is_some() });
        }
        groups.into_iter().flat_map(|(_, rows)| rows).collect()
    }

    /// Asks git which repository each of the `newest` folders is in, and on which branch. It takes a while, and runs
    /// nothing of the folders ([`Repository`]). A folder that is gone, or that git says nothing of, is left out.
    #[must_use]
    pub fn look(&self, newest: usize) -> Looked {
        let mut known: HashMap<PathBuf, Within> = HashMap::new();
        let mut looked = Vec::new();
        for folder in self.folders.iter().take(newest) {
            let Ok(place) = Place::of(&folder.path) else { continue };
            let Some(worktree) = place.real.ancestors().find(|parent| parent.join(".git").exists()) else {
                looked.push((folder.real.clone(), None));
                continue;
            };
            if !known.contains_key(worktree) {
                let Ok(all) = worktrees(&place) else { continue };
                known.extend(all.into_iter().map(|within| (within.worktree.clone(), within)));
            }
            looked.push((folder.real.clone(), known.get(worktree).cloned()));
        }
        Looked(looked)
    }

    /// Takes in what git said. False when it changes nothing.
    pub fn take(&mut self, looked: Looked) -> bool {
        let mut is_news = false;
        for (real, within) in looked.0 {
            if let Some(folder) = self.folders.iter_mut().find(|folder| folder.real == real)
                && folder.within != within
            {
                folder.within = within;
                is_news = true;
            }
        }
        is_news
    }
}

/// Every worktree of the repository that a folder is in.
fn worktrees(place: &Place) -> Result<Vec<Within>, crate::git::GitError> {
    let Some(repository) = Repository::of(place)? else { return Ok(Vec::new()) };
    let all = repository.worktrees()?;
    // one that is gone has no real path, and no folder is in it
    let real = |path: &Path| fs::canonicalize(path).ok().filter(|path| path.to_str().is_some());
    let main = all.iter().find(|one| one.is_main).and_then(|one| real(&one.path));
    let within = all.iter().filter_map(|one| {
        let branch = match &one.head {
            Head::Branch(name) => name.clone(),
            Head::Commit(commit) => commit.short().to_owned(),
        };
        Some(Within { worktree: real(&one.path)?, branch, main: main.clone() })
    });
    Ok(within.collect())
}

/// A folder's own name, or all of its path when it has none.
fn name(folder: &Path) -> String {
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
}

/// A real path as people write it: Windows gives one a prefix.
fn plain(real: &Path) -> PathBuf {
    let plain =
        real.to_str().and_then(|path| path.strip_prefix(r"\\?\")).filter(|path| path.as_bytes().get(1) == Some(&b':'));
    plain.map_or_else(|| real.to_owned(), PathBuf::from)
}

/// The file that keeps them. A clone is the same file.
#[derive(Clone, Debug)]
pub struct RecentsFile {
    path: PathBuf,
    /// The last turn that was written.
    written: Arc<Mutex<u64>>,
}

#[derive(Serialize, Deserialize)]
struct Kept {
    version: u32,
    folders: Vec<Recent>,
}

/// The form of the file. One that says another is left alone: a later version of the app wrote it.
const VERSION: u32 = 1;

impl RecentsFile {
    /// The file at `path`, whose folder is made when it is not there, and what it keeps. One that cannot be understood
    /// keeps nothing, and is written over.
    ///
    /// # Errors
    ///
    /// The system's error when its folder cannot be made or the file cannot be read, and
    /// [`Unsupported`](io::ErrorKind::Unsupported) when a later version of the app wrote it.
    pub fn open(path: PathBuf) -> io::Result<(Self, Recents)> {
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }

        save::create_private(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        if serde_json::from_slice::<Version>(&bytes).is_ok_and(|kept| kept.version > VERSION) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let folders = serde_json::from_slice::<Kept>(&bytes).map_or_default(|kept| kept.folders);
        Ok((Self { path, written: Arc::default() }, Recents { folders }))
    }

    /// Writes the folders whole, in one move. `turn` grows with every change, so that an older list that comes late
    /// does not take a newer one's place.
    ///
    /// # Errors
    ///
    /// The system's error when the file cannot be written; it is then as it was.
    pub fn save(&self, recents: &Recents, turn: u64) -> io::Result<()> {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if turn <= *written {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&Kept { version: VERSION, folders: recents.folders.clone() })?;
        save::put(&self.path, &bytes)?;
        *written = turn;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recent(path: &str, within: Option<(&str, &str, Option<&str>)>) -> Recent {
        let within = within.map(|(worktree, branch, main)| Within {
            worktree: worktree.into(),
            branch: branch.to_owned(),
            main: main.map(PathBuf::from),
        });
        Recent { path: path.into(), real: path.into(), within }
    }

    fn row(kind: Kind, path: &str, is_nested: bool) -> Row {
        Row { kind, path: path.into(), is_nested }
    }

    fn repository(name: &str, path: &str) -> Row {
        row(Kind::Repository(name.to_owned()), path, false)
    }

    #[test]
    fn a_group_stands_where_its_newest_folder_does() {
        let main = Some("/p/shop");
        let recents = Recents {
            folders: vec![
                recent("/p/wt/pay", Some(("/p/wt/pay", "feat/pay", main))),
                recent("/notes", None),
                recent("/p/shop", Some(("/p/shop", "main", main))),
                recent("/p/shop/graphs", Some(("/p/shop", "main", main))),
                recent("/p/bare/fix", Some(("/p/bare/fix", "fix", None))),
            ],
        };
        assert_eq!(
            recents.rows(),
            [
                repository("shop", "/p/shop"),
                row(Kind::Worktree("feat/pay".to_owned()), "/p/wt/pay", true),
                row(Kind::Loose("graphs".to_owned()), "/p/shop/graphs", true),
                row(Kind::Loose("notes".to_owned()), "/notes", false),
                row(Kind::Worktree("fix".to_owned()), "/p/bare/fix", false),
            ]
        );
    }

    #[test]
    fn a_repository_taken_off_leaves_its_worktrees() {
        let main = Some("/p/shop");
        let pay = recent("/p/wt/pay", Some(("/p/wt/pay", "pay", main)));
        let left = [row(Kind::Worktree("pay".to_owned()), "/p/wt/pay", false)];

        // opened before, or only there to head its group
        for opened in [vec![recent("/p/shop", Some(("/p/shop", "main", main)))], vec![]] {
            let mut recents = Recents { folders: [vec![pay.clone()], opened].concat() };
            recents.remove(Path::new("/p/shop"));
            assert_eq!(recents.rows(), left);
        }
    }

    #[test]
    fn a_folder_opened_again_is_first_and_once() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let [shop, notes] = ["shop", "notes"].map(|name| dir.path().join(name));
        let mut recents = Recents::default();
        for folder in [&shop, &notes, &shop.join("../shop")] {
            fs::create_dir_all(&shop)?;
            fs::create_dir_all(&notes)?;
            recents.add(&Place::of(folder)?);
        }
        let paths: Vec<_> = recents.rows().into_iter().map(|row| row.path).collect();
        // as it was last asked for, which Windows writes without the `..`
        assert_eq!(paths, [std::path::absolute(shop.join("../shop"))?, notes]);
        Ok(())
    }

    #[test]
    fn the_file_keeps_the_newest_list_and_no_other() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("delurio/recent.json");
        let (file, none) = RecentsFile::open(path.clone())?;
        assert_eq!(none, Recents::default());

        let some = Recents { folders: vec![recent("/notes", None)] };
        file.save(&some, 2)?;
        file.save(&none, 1)?;
        assert_eq!(RecentsFile::open(path.clone())?.1, some);

        fs::write(&path, "{")?;
        assert_eq!(RecentsFile::open(path.clone())?.1, none, "one that is broken keeps nothing");
        fs::write(&path, r#"{"version":2,"folders":{}}"#)?;
        let later = RecentsFile::open(path).map(|_| ()).map_err(|error| error.kind());
        assert_eq!(later, Err(io::ErrorKind::Unsupported));
        Ok(())
    }
}
