//! The folders the desktop editor opens. A [`Folder`] is one of them: its files as the language engine reads them, and
//! the parts its check runs in; a [`Place`] lists its files ([`Listing`]), reads and saves them ([`File`]), and is
//! watched for changes ([`Watch`]); its flows are found by what they call themselves ([`FlowFile`]). [`Pins`] says
//! which version of delurio each of its files is pinned to, and [`OwnCopy`] is the one installed in it. What is edited
//! and not saved is kept in a [`Journal`], the folders opened before are [`Recents`], and [`git`] says what it knows of
//! a folder. The person's [`Settings`] and the days they saved on ([`SaveDays`]) are kept here too. [`Releases`]
//! fetches a version that is pinned, and [`replay`] has it walk a flow on the running app. Nothing here draws, and
//! opening a folder runs none of its code.

mod file;
mod flows;
pub mod git;
mod journal;
mod listing;
mod own_copy;
mod pins;
mod recent;
mod releases;
pub mod replay;
mod save;
mod settings;
mod spot;
mod usage;
mod watch;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use delurio_check::plan::Plan;
use delurio_core::sources::{Disk, Sources};
use delurio_lang::Workspace;

pub use file::{File, ReadOnly};
pub use flows::FlowFile;
pub use journal::{Edits, Journal};
pub use listing::{Entry, Listing};
pub use own_copy::OwnCopy;
pub use pins::{Pin, Pins};
pub use recent::{Kind, Looked, Recents, RecentsFile, Row};
pub use releases::{NotFetched, Origin, Releases, kept, start_program};
pub use save::SaveError;
pub use settings::{Downloads, Language, Problem, Settings, SettingsFile, Theme};
pub use usage::SaveDays;
pub use watch::{Seen, Watch};

/// Why a folder did not open.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum OpenError {
    /// The path is not there, or cannot be reached.
    #[error("{} cannot be opened", path.display())]
    Unreachable {
        /// The path that was asked for.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// The path is a file.
    #[error("{} is not a folder", .0.display())]
    NotAFolder(PathBuf),
    /// The path is not UTF-8, which the checker's paths are.
    #[error("the path {} is not valid Unicode", .0.display())]
    NotUnicode(PathBuf),
}

impl OpenError {
    /// Whether nothing is at the path any more. A path that leads through a file is one.
    #[must_use]
    pub fn is_gone(&self) -> bool {
        let Self::Unreachable { source, .. } = self else { return false };
        matches!(source.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
    }
}

/// A folder that is there and can be read, before anything in it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    path: PathBuf,
    real: PathBuf,
}

impl Place {
    /// Finds the folder at `path`, which may be relative to the working directory.
    ///
    /// # Errors
    ///
    /// [`OpenError`] when `path` cannot be reached or read, is a file, or is not valid Unicode.
    pub fn of(path: &Path) -> Result<Self, OpenError> {
        let unreachable = |source| OpenError::Unreachable { path: path.to_owned(), source };
        let path = std::path::absolute(path).map_err(unreachable)?;
        let unreachable = |source| OpenError::Unreachable { path: path.clone(), source };
        if !std::fs::metadata(&path).map_err(unreachable)?.is_dir() {
            return Err(OpenError::NotAFolder(path));
        }
        std::fs::read_dir(&path).map_err(unreachable)?;
        let real = std::fs::canonicalize(&path).map_err(unreachable)?;
        if path.to_str().is_none() {
            return Err(OpenError::NotUnicode(path));
        }
        Ok(Self { path, real })
    }

    /// The folder's path as it was asked for, absolute.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The folder's own name.
    #[must_use]
    pub fn name(&self) -> &str {
        // `..` and `/` end in no name of their own
        let name = self.path.file_name().or_else(|| self.real.file_name());
        name.and_then(|name| name.to_str()).or_else(|| self.path.to_str()).unwrap_or_default()
    }

    /// Whether the path, with every link followed, is the folder's.
    #[must_use]
    pub fn is_at(&self, real: &Path) -> bool {
        self.real == real
    }

    /// The path from the folder, `/` between its parts, of something in it, every link followed: what a [`Watch`] names.
    /// Empty for the folder. None when it is not in it, or its name is not valid Unicode.
    #[must_use]
    pub fn name_of(&self, real: &Path) -> Option<String> {
        let parts = real.strip_prefix(&self.real).ok()?.iter().map(|part| part.to_str());
        Some(parts.collect::<Option<Vec<_>>>()?.join("/"))
    }

    /// Whether both are one folder, by whatever paths and links they were reached.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        self.real == other.real
    }
}

/// A folder of graphs, open.
pub struct Folder {
    workspace: Workspace,
    plan: Plan,
}

impl fmt::Debug for Folder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Folder").field("plan", &self.plan).finish_non_exhaustive()
    }
}

impl Folder {
    /// Opens the folder at `path`, reading its files from the disk.
    ///
    /// # Errors
    ///
    /// [`OpenError`] when `path` cannot be reached, is a file, or is not valid Unicode.
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        let place = Place::of(path)?;
        let Some(root) = place.path.to_str() else { return Err(OpenError::NotUnicode(place.path)) };
        let disk: Arc<dyn Sources> = Arc::new(Disk);
        Ok(Self { workspace: Workspace::new(root, Arc::clone(&disk)), plan: Plan::of(root, &disk) })
    }

    /// The folder as the language engine reads it.
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// The parts the folder's check runs in while it is edited.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    /// The repository's own example of a folder of flows, which its checker's tests read too.
    fn notes() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/notes")
    }

    #[test]
    fn opens_a_folder_of_graphs_in_its_units() -> Result<(), OpenError> {
        let folder = Folder::open(&notes())?;

        assert_eq!(folder.plan().whole, None, "the folder is checked in units");
        let names: Vec<_> = folder.plan().units.iter().filter_map(|unit| unit.rsplit(['/', '\\']).next()).collect();
        assert!(names.contains(&"edit"), "edit is one of its units: {names:?}");
        Ok(())
    }

    #[test]
    fn reads_a_file_through_the_language_engine() -> Result<(), OpenError> {
        let folder = Folder::open(&notes())?;

        let flow = format!("{}/edit/flow.yaml", folder.workspace().root());
        let text = folder.workspace().snapshot().text(&flow);
        assert!(text.is_some_and(|text| text.contains("delurio-graph/0")), "{flow} is read from the disk");
        Ok(())
    }

    #[test]
    fn names_what_is_in_it_and_nothing_else() -> Result<(), OpenError> {
        let place = Place::of(&notes())?;
        let named = |path: &str| place.name_of(&place.real.join(path));
        assert_eq!(named("edit").as_deref(), Some("edit"));
        assert_eq!(named(&format!("edit{}flow.yaml", std::path::MAIN_SEPARATOR)).as_deref(), Some("edit/flow.yaml"));
        assert_eq!(place.name_of(&place.real).as_deref(), Some(""));
        assert_eq!(place.real.parent().and_then(|above| place.name_of(above)), None);
        Ok(())
    }

    #[test]
    fn refuses_a_path_that_is_not_there() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let gone = dir.path().join("gone");

        assert_matches!(Folder::open(&gone), Err(OpenError::Unreachable { path, .. }) if path == gone);
        Ok(())
    }

    #[test]
    fn refuses_a_file() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("flow.yaml");
        std::fs::write(&file, "")?;

        assert_matches!(Folder::open(&file), Err(OpenError::NotAFolder(path)) if path == file);
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn a_folder_reached_by_a_link_is_the_same_folder() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let (shop, other, link) = (dir.path().join("shop"), dir.path().join("other"), dir.path().join("link"));
        std::fs::create_dir(&shop)?;
        std::fs::create_dir(&other)?;
        std::os::unix::fs::symlink(&shop, &link)?;

        let place = Place::of(&shop)?;
        for same in [&link, &shop.join("../shop"), &shop.join(".")] {
            assert!(place.is_same(&Place::of(same)?), "{}", same.display());
        }
        assert!(!place.is_same(&Place::of(&other)?));
        Ok(())
    }

    #[test]
    fn a_folder_has_a_name_however_it_is_asked_for() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let shop = dir.path().join("shop");
        std::fs::create_dir_all(shop.join("graphs"))?;

        assert_eq!(Place::of(&shop)?.name(), "shop");
        assert_eq!(Place::of(&shop.join("graphs/.."))?.name(), "shop");
        Ok(())
    }
}
