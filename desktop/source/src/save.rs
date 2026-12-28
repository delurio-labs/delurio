//! A folder's files on disk: read whole, and saved whole in one move.
//!
//! A save writes a new file beside the old one and renames it over it, so a process that dies on the way leaves the old
//! file or the new one. The new file takes the old one's permissions, and its owner where the person may give it; other
//! hard links to the old file keep the old text.

use std::ffi::OsStr;
use std::fs::{self, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use delurio_core::sources::{LARGEST, read_at_most};
use tempfile::NamedTempFile;

use crate::Place;
use crate::file::{File, ReadOnly};

/// Why a file was not saved. What is on disk is then as it was.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SaveError {
    /// What is on disk is not what the person last saw there: another program wrote the file, or deleted it.
    #[error("the file changed on disk")]
    ChangedOnDisk,
    /// The file takes no edit.
    #[error("the file is read-only")]
    ReadOnly(ReadOnly),
    /// The system refused.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// What the name of a file being written begins and ends with, until it is renamed.
pub(crate) const NEW: (&str, &str) = (".delurio-", ".tmp");

/// Whether the name is that of a file being written.
pub(crate) fn is_new(name: &OsStr) -> bool {
    let name = name.as_encoded_bytes();
    name.starts_with(NEW.0.as_bytes()) && name.ends_with(NEW.1.as_bytes())
}

/// Makes a folder that only the person can look into.
pub(crate) fn create_private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(folder)
}

/// Writes a file of the app's own whole, and renames it into place.
pub(crate) fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    // on Unix it is the person's alone from the start
    let mut new = tempfile::Builder::new().prefix(NEW.0).suffix(NEW.1).tempfile_in(folder)?;
    new.write_all(bytes)?;
    new.as_file().sync_data()?;
    new.persist(path)?;
    Ok(())
}

impl Place {
    /// Reads a file of the folder: `file` is its path from the folder, `/` between its parts.
    ///
    /// # Errors
    ///
    /// The system's error when the file is not there or cannot be read, and
    /// [`IsADirectory`](io::ErrorKind::IsADirectory) or [`InvalidInput`](io::ErrorKind::InvalidInput) when it is no
    /// file, and [`FileTooLarge`](io::ErrorKind::FileTooLarge) when it is over [`LARGEST`].
    pub fn read(&self, file: &str) -> io::Result<File> {
        let real = self.real_path(file)?;
        let bytes = read_at_most(&real, LARGEST)?;
        Ok(File::new(bytes, self.read_only(file, &real)))
    }

    /// Saves a text over `known`, what the person last saw of the file, and gives the file as it is on disk now.
    /// Whatever the edits did not touch keeps its bytes ([`File::with_text`]).
    ///
    /// # Errors
    ///
    /// [`SaveError`] when the file is no longer `known`, is read-only, or cannot be written.
    pub fn save(&self, file: &str, known: &File, text: &str) -> Result<File, SaveError> {
        let real = match self.real_path(file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound && known.is_on_disk() => {
                return Err(SaveError::ChangedOnDisk);
            }
            found => found?,
        };
        if let Some(why) = self.read_only(file, &real) {
            return Err(SaveError::ReadOnly(why));
        }
        match read_at_most(&real, LARGEST) {
            Ok(bytes) if known.is_on_disk() && bytes == known.bytes() => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound && !known.is_on_disk() => {}
            Ok(_) => return Err(SaveError::ChangedOnDisk),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(SaveError::ChangedOnDisk),
            Err(error) => return Err(error.into()),
        }
        let bytes = known.with_text(text);
        match replace(&real, &bytes, known.is_on_disk()) {
            // it came back since it was looked for
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(SaveError::ChangedOnDisk),
            Err(error) => Err(error.into()),
            Ok(()) => Ok(File::new(bytes, None)),
        }
    }

    /// The folder a file is in, when a link leads to it out of this one.
    #[must_use]
    pub fn folder_outside(&self, file: &str) -> Option<PathBuf> {
        let real = self.real_path(file).ok()?;
        (!real.starts_with(&self.real)).then(|| real.parent().map(Path::to_owned))?
    }

    /// Where the file is once every link is followed. A file that is not there is looked for in its folder.
    pub(crate) fn real_path(&self, file: &str) -> io::Result<PathBuf> {
        let path = self.path().join(file);
        match fs::canonicalize(&path) {
            // a link to nothing is not a place to write
            Err(error) if error.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(&path).is_err() => {
                let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return Err(error) };
                Ok(fs::canonicalize(folder)?.join(name))
            }
            found => found,
        }
    }

    pub(crate) fn read_only(&self, file: &str, real: &Path) -> Option<ReadOnly> {
        if !real.starts_with(&self.real) {
            Some(ReadOnly::Outside)
        } else if is_generated(file) || real.strip_prefix(&self.real).ok()?.to_str().is_some_and(is_generated) {
            Some(ReadOnly::Generated)
        } else if !may_replace(real) {
            Some(ReadOnly::NoPermission)
        } else {
            None
        }
    }
}

/// Whether delurio's tools write the file: SPEC.md's "written by the tools; never by hand", and what is extracted from
/// an application's code.
fn is_generated(file: &str) -> bool {
    let mut parts = file.split(['/', '\\']).rev();
    let name = parts.next().unwrap_or_default();
    name == "anchors.lock.yaml" || name == "nav.extracted.yaml" || parts.any(|folder| matches!(folder, "viz" | "video"))
}

/// Whether the person may write the file, and put another in its place. A file that is not there needs its folder alone.
#[cfg(unix)]
fn may_replace(real: &Path) -> bool {
    use rustix::fs::{Access, access};
    let may = |path: &Path| !matches!(access(path, Access::WRITE_OK), Err(error) if error != rustix::io::Errno::NOENT);
    may(real) && real.parent().is_none_or(may)
}

#[cfg(not(unix))]
fn may_replace(real: &Path) -> bool {
    !fs::metadata(real).is_ok_and(|metadata| metadata.permissions().readonly())
}

/// Puts a file with these bytes at `path`, over the one there or where there is none.
fn replace(path: &Path, bytes: &[u8], over: bool) -> io::Result<()> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    sweep(folder);
    let mut name = tempfile::Builder::new();
    name.prefix(NEW.0).suffix(NEW.1);
    #[cfg(unix)]
    if !over {
        use std::os::unix::fs::PermissionsExt as _;
        // what any program asks for; the person's umask takes from it
        name.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut new = name.tempfile_in(folder)?;
    // held while it is written, so that another save does not take it for one left behind; some file systems have none
    let _ = new.as_file().try_lock();
    if over {
        take_after(&new, &fs::metadata(path)?)?;
    }
    new.write_all(bytes)?;
    new.as_file().sync_all()?;
    if over { new.persist(path) } else { new.persist_noclobber(path) }?;
    // the rename itself outlives a power cut once its folder is written; the file is whole either way
    #[cfg(unix)]
    let _ = fs::File::open(folder).and_then(|folder| folder.sync_all());
    Ok(())
}

/// Gives the new file the old one's permissions, before it has a byte to read.
fn take_after(new: &NamedTempFile, old: &fs::Metadata) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, fchown};
        // only root gives a file away, and a person only to a group of theirs
        let _ = fchown(new.as_file(), None, Some(old.gid()));
        let _ = fchown(new.as_file(), Some(old.uid()), None);
    }
    new.as_file().set_permissions(old.permissions())
}

/// How old a file being written must be before it can be one that a dead process left.
const LEFT: Duration = Duration::from_secs(60);

/// Removes what a process that died in a save left in the folder.
pub(crate) fn sweep(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let is_old = |file: &fs::File| {
            let changed = file.metadata().and_then(|metadata| metadata.modified());
            changed.is_ok_and(|changed| changed.elapsed().is_ok_and(|age| age > LEFT))
        };
        if is_new(&entry.file_name())
            && entry.file_type().is_ok_and(|kind| kind.is_file())
            && let Ok(file) = fs::File::open(entry.path())
            && is_old(&file)
            && !matches!(file.try_lock(), Err(TryLockError::WouldBlock))
        {
            drop(file);
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;
    use std::time::SystemTime;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    /// A folder `shop` with a file in it, and room beside it.
    struct Shop {
        dir: tempfile::TempDir,
        place: Place,
    }

    const FLOW: &str = "flow.yaml";

    impl Shop {
        fn with(bytes: &[u8]) -> Result<Self, Box<dyn std::error::Error>> {
            let dir = tempfile::tempdir()?;
            fs::create_dir(dir.path().join("shop"))?;
            fs::write(dir.path().join("shop").join(FLOW), bytes)?;
            let place = Place::of(&dir.path().join("shop"))?;
            Ok(Self { dir, place })
        }

        fn path(&self, file: &str) -> PathBuf {
            self.place.path().join(file)
        }

        /// The names in the folder.
        fn names(&self) -> io::Result<Vec<String>> {
            let names = fs::read_dir(self.place.path())?.map(|entry| Ok(entry?.file_name().display().to_string()));
            let mut names = names.collect::<io::Result<Vec<_>>>()?;
            names.sort();
            Ok(names)
        }
    }

    #[test]
    fn a_save_changes_the_edited_bytes_alone_and_leaves_nothing_beside_the_file() -> Outcome {
        let shop = Shop::with(b"\xef\xbb\xbfid: old, and longer\r\n# \xe9\nend: 1\r\n")?;

        let file = shop.place.read(FLOW)?;
        assert_eq!(file.text(), "id: old, and longer\n# \u{fffd}\nend: 1\n");
        let saved = shop.place.save(FLOW, &file, "id: new\n# \u{fffd}\nend: 1\n")?;

        let expected = b"\xef\xbb\xbfid: new\r\n# \xe9\nend: 1\r\n";
        assert_eq!(fs::read(shop.path(FLOW))?, expected);
        assert_eq!(saved.bytes(), expected);
        assert_eq!(shop.names()?, [FLOW]);
        Ok(())
    }

    #[test]
    fn a_file_that_changed_since_it_was_read_is_not_written_over() -> Outcome {
        let shop = Shop::with(b"id: old\n")?;
        let file = shop.place.read(FLOW)?;

        fs::write(shop.path(FLOW), "id: theirs\n")?;
        assert_matches!(shop.place.save(FLOW, &file, "id: mine\n"), Err(SaveError::ChangedOnDisk));
        assert_eq!(fs::read_to_string(shop.path(FLOW))?, "id: theirs\n");

        fs::remove_file(shop.path(FLOW))?;
        assert_matches!(shop.place.save(FLOW, &file, "id: mine\n"), Err(SaveError::ChangedOnDisk));
        assert_eq!(shop.names()?, [""; 0]);

        // known to be gone, it is written again, unless it came back
        let gone = file.deleted();
        let saved = shop.place.save(FLOW, &gone, "id: mine\n")?;
        assert_eq!(fs::read_to_string(shop.path(FLOW))?, "id: mine\n");
        assert!(saved.is_on_disk());
        assert_matches!(shop.place.save(FLOW, &gone, "id: again\n"), Err(SaveError::ChangedOnDisk));
        Ok(())
    }

    #[test]
    fn a_read_only_file_is_read_and_not_written() -> Outcome {
        let shop = Shop::with(b"id: old\n")?;
        let mut permissions = fs::metadata(shop.path(FLOW))?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(shop.path(FLOW), permissions)?;
        #[cfg(unix)]
        if rustix::process::geteuid().is_root() {
            return Ok(());
        }

        let file = shop.place.read(FLOW)?;
        assert_eq!(file.read_only(), Some(ReadOnly::NoPermission));
        let refused = shop.place.save(FLOW, &file, "id: new\n");
        assert_matches!(refused, Err(SaveError::ReadOnly(ReadOnly::NoPermission)));
        assert_eq!(fs::read_to_string(shop.path(FLOW))?, "id: old\n");
        assert_eq!(shop.names()?, [FLOW]);
        Ok(())
    }

    #[test]
    fn what_the_tools_write_is_read_only() -> Outcome {
        let shop = Shop::with(b"")?;
        fs::create_dir_all(shop.path("pay/viz"))?;
        for (file, why) in [
            ("pay/viz/flow.mmd", Some(ReadOnly::Generated)),
            ("pay/anchors.lock.yaml", Some(ReadOnly::Generated)),
            ("pay/viz.yaml", None),
        ] {
            fs::write(shop.path(file), "")?;
            assert_eq!(shop.place.read(file)?.read_only(), why, "{file}");
        }
        Ok(())
    }

    #[test]
    fn a_path_out_of_the_folder_is_read_only() -> Outcome {
        let shop = Shop::with(b"")?;
        let beside = shop.dir.path().join("beside.yaml");
        fs::write(&beside, "id: old\n")?;
        for file in ["../beside.yaml", beside.to_str().ok_or("a path in Unicode")?] {
            let read = shop.place.read(file)?;
            assert_eq!(read.read_only(), Some(ReadOnly::Outside), "{file}");
            let refused = shop.place.save(file, &read, "id: new\n");
            assert_matches!(refused, Err(SaveError::ReadOnly(ReadOnly::Outside)), "{file}");
        }
        assert_eq!(fs::read_to_string(&beside)?, "id: old\n");
        Ok(())
    }

    #[test]
    fn what_is_no_file_is_not_read() -> Outcome {
        let shop = Shop::with(b"")?;
        fs::create_dir(shop.path("pay"))?;
        assert_matches!(shop.place.read("pay"), Err(error) if error.kind() == io::ErrorKind::IsADirectory);
        assert_matches!(shop.place.read("gone.yaml"), Err(error) if error.kind() == io::ErrorKind::NotFound);
        Ok(())
    }

    #[test]
    fn a_file_too_large_is_neither_read_nor_saved_over() -> Outcome {
        let shop = Shop::with(b"id: old\n")?;
        let known = shop.place.read(FLOW)?;
        fs::File::options().write(true).open(shop.path(FLOW))?.set_len(LARGEST + 1)?;
        assert_matches!(shop.place.read(FLOW), Err(error) if error.kind() == io::ErrorKind::FileTooLarge);
        let refused = shop.place.save(FLOW, &known, "id: new\n");
        assert_matches!(refused, Err(SaveError::Io(error)) if error.kind() == io::ErrorKind::FileTooLarge);
        assert_eq!(fs::metadata(shop.path(FLOW))?.len(), LARGEST + 1);
        Ok(())
    }

    #[test]
    fn what_a_dead_process_left_is_swept_and_what_a_live_one_writes_is_not() -> Outcome {
        let shop = Shop::with(b"id: old\n")?;
        let long_ago = SystemTime::now() - 2 * LEFT;
        let [left, _young, held] =
            [(".delurio-left.tmp", true), (".delurio-young.tmp", false), (".delurio-held.tmp", true)].map(
                |(name, is_old)| {
                    let file = fs::File::create(shop.path(name)).expect("a new file");
                    if is_old {
                        file.set_modified(long_ago).expect("its time can be set");
                    }
                    file
                },
            );
        held.lock()?;
        drop(left);

        let file = shop.place.read(FLOW)?;
        shop.place.save(FLOW, &file, "id: new\n")?;
        assert_eq!(shop.names()?, [".delurio-held.tmp", ".delurio-young.tmp", FLOW]);
        Ok(())
    }

    #[cfg(unix)]
    mod links {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        use super::*;

        #[test]
        fn a_link_in_the_folder_is_followed_and_the_permissions_stay() -> Outcome {
            let shop = Shop::with(b"id: old\n")?;
            fs::set_permissions(shop.path(FLOW), fs::Permissions::from_mode(0o640))?;
            symlink(FLOW, shop.path("link.yaml"))?;

            let file = shop.place.read("link.yaml")?;
            assert_eq!(file.read_only(), None);
            shop.place.save("link.yaml", &file, "id: new\n")?;
            assert_eq!(fs::read_to_string(shop.path(FLOW))?, "id: new\n");
            assert_eq!(fs::metadata(shop.path(FLOW))?.permissions().mode() & 0o777, 0o640);
            assert!(fs::symlink_metadata(shop.path("link.yaml"))?.is_symlink());
            Ok(())
        }

        /// Opening one would wait for a writer that never comes.
        #[test]
        fn a_pipe_is_not_read() -> Outcome {
            let shop = Shop::with(b"")?;
            assert!(std::process::Command::new("mkfifo").arg(shop.path("pipe.yaml")).status()?.success());
            symlink("pipe.yaml", shop.path("link.yaml"))?;
            for file in ["pipe.yaml", "link.yaml"] {
                assert_matches!(shop.place.read(file), Err(e) if e.kind() == io::ErrorKind::InvalidInput, "{file}");
            }
            Ok(())
        }

        #[test]
        fn a_link_out_of_the_folder_is_read_only() -> Outcome {
            let shop = Shop::with(b"")?;
            let other = shop.dir.path().join("shop-other");
            fs::create_dir(&other)?;
            fs::write(other.join(FLOW), "id: old\n")?;
            symlink(other.join(FLOW), shop.path("file.yaml"))?;
            symlink(&other, shop.path("folder"))?;
            symlink("folder", shop.path("twice"))?;

            for file in ["file.yaml", "folder/flow.yaml", "twice/flow.yaml"] {
                let read = shop.place.read(file)?;
                assert_eq!((read.text(), read.read_only()), ("id: old\n", Some(ReadOnly::Outside)), "{file}");
                let refused = shop.place.save(file, &read, "id: new\n");
                assert_matches!(refused, Err(SaveError::ReadOnly(ReadOnly::Outside)), "{file}");
            }
            // nor is a new file made there
            let new = shop.place.save("folder/new.yaml", &File::from("").deleted(), "id: new\n");
            assert_matches!(new, Err(SaveError::ReadOnly(ReadOnly::Outside)));
            assert_eq!(fs::read_to_string(other.join(FLOW))?, "id: old\n");
            assert_eq!(fs::read_dir(&other)?.count(), 1);
            Ok(())
        }

        /// The file was in the folder when it was read.
        #[test]
        fn a_file_that_became_a_link_out_of_the_folder_is_not_written() -> Outcome {
            let shop = Shop::with(b"id: old\n")?;
            let beside = shop.dir.path().join("beside.yaml");
            fs::write(&beside, "id: old\n")?;
            let file = shop.place.read(FLOW)?;
            fs::remove_file(shop.path(FLOW))?;
            symlink(&beside, shop.path(FLOW))?;

            let refused = shop.place.save(FLOW, &file, "id: new\n");
            assert_matches!(refused, Err(SaveError::ReadOnly(ReadOnly::Outside)));
            assert_eq!(fs::read_to_string(&beside)?, "id: old\n");
            Ok(())
        }

        #[test]
        fn a_folder_opened_by_a_link_holds_its_own_files() -> Outcome {
            let shop = Shop::with(b"id: old\n")?;
            let link = shop.dir.path().join("link");
            symlink(shop.place.path(), &link)?;
            let place = Place::of(&link)?;
            assert_eq!(place.read(FLOW)?.read_only(), None);
            Ok(())
        }

        #[test]
        fn a_link_to_nothing_is_not_written() -> Outcome {
            let shop = Shop::with(b"")?;
            symlink("gone.yaml", shop.path("link.yaml"))?;
            let new = shop.place.save("link.yaml", &File::from("").deleted(), "id: new\n");
            assert_matches!(new, Err(SaveError::Io(error)) if error.kind() == io::ErrorKind::NotFound);
            assert_eq!(shop.names()?, [FLOW, "link.yaml"]);
            Ok(())
        }

        #[test]
        fn a_file_in_a_folder_that_takes_none_is_read_only() -> Outcome {
            let shop = Shop::with(b"id: old\n")?;
            if rustix::process::geteuid().is_root() {
                return Ok(());
            }
            fs::set_permissions(shop.place.path(), fs::Permissions::from_mode(0o555))?;
            let read = shop.place.read(FLOW);
            fs::set_permissions(shop.place.path(), fs::Permissions::from_mode(0o755))?;
            assert_eq!(read?.read_only(), Some(ReadOnly::NoPermission));
            Ok(())
        }

        #[test]
        fn what_is_neither_a_file_nor_a_folder_is_refused() -> Outcome {
            let shop = Shop::with(b"")?;
            drop(std::os::unix::net::UnixListener::bind(shop.path("socket"))?);
            assert_matches!(shop.place.read("socket"), Err(error) if error.kind() == io::ErrorKind::InvalidInput);
            Ok(())
        }
    }
}
