//! The folders the desktop editor opens. A [`Folder`] is one of them: its files as the language engine reads them, and
//! the parts its check runs in. Nothing here draws, and opening a folder runs none of its code.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use delurio_check::plan::Plan;
use delurio_core::sources::{Disk, Sources};
use delurio_lang::Workspace;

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
        source: std::io::Error,
    },
    /// The path is a file.
    #[error("{} is not a folder", .0.display())]
    NotAFolder(PathBuf),
    /// The path is not UTF-8, which the checker's paths are.
    #[error("the path {} is not valid Unicode", .0.display())]
    NotUnicode(PathBuf),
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
        let absolute =
            std::path::absolute(path).map_err(|source| OpenError::Unreachable { path: path.to_owned(), source })?;
        let metadata =
            std::fs::metadata(&absolute).map_err(|source| OpenError::Unreachable { path: absolute.clone(), source })?;
        if !metadata.is_dir() {
            return Err(OpenError::NotAFolder(absolute));
        }
        let Some(root) = absolute.to_str() else { return Err(OpenError::NotUnicode(absolute)) };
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
    #[cfg_attr(windows, ignore = "delurio-core takes a path with a drive letter for a relative one and finds no graph")]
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
}
