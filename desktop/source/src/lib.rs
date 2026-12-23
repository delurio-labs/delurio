//! The folders the desktop editor opens. A [`Folder`] is one of them: its files as the language engine reads them, and
//! the parts its check runs in. Nothing here draws, and opening a folder runs none of its code.

use std::fmt;
use std::io::{self, Write as _};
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
        source: io::Error,
    },
    /// The path is a file.
    #[error("{} is not a folder", .0.display())]
    NotAFolder(PathBuf),
    /// The path is not UTF-8, which the checker's paths are.
    #[error("the path {} is not valid Unicode", .0.display())]
    NotUnicode(PathBuf),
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

    /// Whether both are one folder, by whatever paths and links they were reached.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        self.real == other.real
    }
}

/// Writes a file whole and in one move: a new file beside it, then renamed over it, so a crash leaves the old text or
/// the new one. A link is followed, and the file keeps its permissions.
///
/// # Errors
///
/// The system's error when the file cannot be written. The old text is then still there.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    let path = match std::fs::canonicalize(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_owned(),
        found => found?,
    };
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut new = tempfile::Builder::new().prefix(".delurio-").tempfile_in(folder)?;
    new.write_all(text.as_bytes())?;
    match std::fs::metadata(&path) {
        // a rename would replace it all the same
        Ok(old) if old.permissions().readonly() => return Err(io::ErrorKind::PermissionDenied.into()),
        Ok(old) => new.as_file().set_permissions(old.permissions())?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    new.as_file().sync_all()?;
    new.persist(&path)?;
    Ok(())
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

    #[test]
    fn a_write_replaces_the_text_and_leaves_nothing_beside_it() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("flow.yaml");
        std::fs::write(&file, "id: old, and longer\r\n")?;

        write(&file, "id: new\r\n")?;
        assert_eq!(std::fs::read_to_string(&file)?, "id: new\r\n");
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn a_read_only_file_is_not_written() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("flow.yaml");
        std::fs::write(&file, "id: old\n")?;
        let mut permissions = std::fs::metadata(&file)?.permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions)?;

        assert_matches!(write(&file, "id: new\n"), Err(error) if error.kind() == io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_to_string(&file)?, "id: old\n");
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn a_write_follows_a_link_and_keeps_the_permissions() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir()?;
        let (file, link) = (dir.path().join("flow.yaml"), dir.path().join("link.yaml"));
        std::fs::write(&file, "id: old\n")?;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640))?;
        std::os::unix::fs::symlink(&file, &link)?;

        write(&link, "id: new\n")?;
        assert_eq!(std::fs::read_to_string(&file)?, "id: new\n");
        assert_eq!(std::fs::metadata(&file)?.permissions().mode() & 0o777, 0o640);
        assert!(std::fs::symlink_metadata(&link)?.is_symlink());
        Ok(())
    }
}
