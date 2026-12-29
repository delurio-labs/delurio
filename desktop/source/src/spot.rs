//! Where a file is to be saved. On Unix its folder is opened once, from the root of what the person opened and through no
//! link, and all that a save does is done in that folder: whoever else can write there cannot lead the save out of it by
//! putting a link in a folder's place meanwhile. Elsewhere each step finds the folder by its path again.

pub(crate) use imp::Spot;

#[cfg(unix)]
mod imp {
    use std::ffi::{OsStr, OsString};
    use std::fs::{File, Metadata, Permissions};
    use std::io::{self, Read as _, Write as _};
    use std::os::fd::OwnedFd;
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, fchown};
    use std::path::{Component, Path};
    use std::time::SystemTime;

    use delurio_core::sources::LARGEST;
    use rustix::fs::{AtFlags, Mode, OFlags, open, openat, renameat, unlinkat};

    use crate::save::{NEW, sweep};

    const FOLDER: OFlags = OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);

    /// How often another name is tried for the new file.
    const TRIES: usize = 16;

    /// A file's name in its folder, which is open.
    pub(crate) struct Spot {
        folder: OwnedFd,
        name: OsString,
    }

    impl Spot {
        /// The place of `real` under `root`, neither of which has a link in it: one that is there now came since they
        /// were looked up, and is refused.
        pub(crate) fn open(root: &Path, real: &Path) -> io::Result<Self> {
            let within = real.strip_prefix(root).map_err(|_| io::ErrorKind::InvalidInput)?;
            let (Some(folders), Some(name)) = (within.parent(), within.file_name()) else {
                return Err(io::ErrorKind::InvalidInput.into());
            };
            let mut folder = open(root, FOLDER, Mode::empty())?;
            for part in folders.components() {
                let Component::Normal(part) = part else { return Err(io::ErrorKind::InvalidInput.into()) };
                folder = openat(&folder, part, FOLDER, Mode::empty())?;
            }
            // what it removes is only what a save left behind, wherever the path leads by now
            real.parent().inspect(|folder| sweep(folder));
            Ok(Self { folder, name: name.to_owned() })
        }

        /// The file that is there, opened: it is one, and no link, pipe or device.
        fn file(&self) -> io::Result<(File, Metadata)> {
            // a pipe would have it wait
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let file = File::from(openat(&self.folder, &self.name, flags, Mode::empty())?);
            let metadata = file.metadata()?;
            if metadata.is_file() {
                Ok((file, metadata))
            } else if metadata.is_dir() {
                Err(io::ErrorKind::IsADirectory.into())
            } else {
                Err(io::ErrorKind::InvalidInput.into())
            }
        }

        /// What the file holds.
        pub(crate) fn read(&self) -> io::Result<Vec<u8>> {
            let mut bytes = Vec::new();
            self.file()?.0.take(LARGEST + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > LARGEST { Err(io::ErrorKind::FileTooLarge.into()) } else { Ok(bytes) }
        }

        /// Puts a file with these bytes there, over the one there or where there is none.
        pub(crate) fn replace(&self, bytes: &[u8], over: bool) -> io::Result<()> {
            // with none there, what any program asks for; the person's umask takes from it
            let mut new = self.new_file(if over { 0o600 } else { 0o666 })?;
            // held while it is written, so that another save does not take it for one left behind; some file systems
            // have none
            let _ = new.file.try_lock();
            if over {
                take_after(&new.file, &self.file()?.1)?;
            }
            new.file.write_all(bytes)?;
            new.file.sync_all()?;
            if over {
                renameat(&self.folder, &new.name, &self.folder, &self.name)?;
            } else {
                self.put_where_none_is(&new.name)?;
            }
            // the rename itself outlives a power cut once its folder is written; the file is whole either way
            let _ = rustix::fs::fsync(&self.folder);
            Ok(())
        }

        /// A new file beside it, which is gone again unless it is renamed.
        fn new_file(&self, mode: u32) -> io::Result<New<'_>> {
            let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let mut taken = io::ErrorKind::AlreadyExists.into();
            for _ in 0..TRIES {
                let now = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
                let thread = std::thread::current().id();
                let name = format!("{}{}-{thread:?}-{now}{}", NEW.0, std::process::id(), NEW.1);
                match openat(&self.folder, &name, flags, Mode::from_raw_mode(mode as _)) {
                    Ok(file) => return Ok(New { folder: &self.folder, name: name.into(), file: file.into() }),
                    Err(rustix::io::Errno::EXIST) => taken = rustix::io::Errno::EXIST.into(),
                    Err(error) => return Err(error.into()),
                }
            }
            Err(taken)
        }

        fn put_where_none_is(&self, new: &OsStr) -> io::Result<()> {
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            {
                use rustix::{fs::RenameFlags, fs::renameat_with, io::Errno};
                match renameat_with(&self.folder, new, &self.folder, &self.name, RenameFlags::NOREPLACE) {
                    // a kernel or a file system that has no such rename
                    Err(Errno::NOSYS | Errno::INVAL | Errno::NOTSUP) => {}
                    done => return Ok(done?),
                }
            }
            // a second name for it, refused where there is a file; the first one goes with `New`
            Ok(rustix::fs::linkat(&self.folder, new, &self.folder, &self.name, AtFlags::empty())?)
        }
    }

    /// A file being written.
    struct New<'a> {
        folder: &'a OwnedFd,
        name: OsString,
        file: File,
    }

    impl Drop for New<'_> {
        fn drop(&mut self) {
            // once it was renamed there is none of this name
            let _ = unlinkat(self.folder, &self.name, AtFlags::empty());
        }
    }

    /// Gives the new file the old one's permissions, before it has a byte to read.
    fn take_after(new: &File, old: &Metadata) -> io::Result<()> {
        // only root gives a file away, and a person only to a group of theirs
        let _ = fchown(new, None, Some(old.gid()));
        let _ = fchown(new, Some(old.uid()), None);
        new.set_permissions(Permissions::from_mode(old.mode()))
    }

    #[cfg(test)]
    mod tests {
        use std::os::unix::fs::symlink;
        use std::{assert_matches, fs};

        use super::*;

        type Outcome = Result<(), Box<dyn std::error::Error>>;

        /// `shop/pay/flow.yaml`, and `other/flow.yaml` beside the shop.
        fn shop() -> io::Result<(tempfile::TempDir, std::path::PathBuf)> {
            let dir = tempfile::tempdir()?;
            let at = fs::canonicalize(dir.path())?;
            for folder in ["shop/pay", "other"] {
                fs::create_dir_all(at.join(folder))?;
                fs::write(at.join(folder).join("flow.yaml"), "id: old\n")?;
            }
            Ok((dir, at))
        }

        /// Puts a link that leads out of the shop in its folder's place.
        fn swap(at: &Path) -> io::Result<()> {
            fs::rename(at.join("shop/pay"), at.join("shop/was"))?;
            symlink(at.join("other"), at.join("shop/pay"))
        }

        #[test]
        fn a_folder_that_became_a_link_since_it_was_opened_leads_nowhere() -> Outcome {
            let (_dir, at) = shop()?;
            for (name, over) in [("flow.yaml", true), ("new.yaml", false)] {
                let spot = Spot::open(&at.join("shop"), &at.join("shop/pay").join(name))?;
                swap(&at)?;
                spot.replace(b"id: new\n", over)?;
                assert_eq!(fs::read_to_string(at.join("shop/was").join(name))?, "id: new\n", "where it was opened");
                assert_eq!(fs::read_to_string(at.join("other/flow.yaml"))?, "id: old\n");
                assert_eq!(fs::read_dir(at.join("other"))?.count(), 1, "and nothing else came there");
                fs::remove_file(at.join("shop/pay"))?;
                fs::rename(at.join("shop/was"), at.join("shop/pay"))?;
            }
            Ok(())
        }

        #[test]
        fn a_link_that_came_since_the_path_was_looked_up_is_not_followed() -> Outcome {
            let (_dir, at) = shop()?;
            let real = at.join("shop/pay/flow.yaml");
            let spot = Spot::open(&at.join("shop"), &real)?;
            fs::remove_file(&real)?;
            symlink(at.join("other/flow.yaml"), &real)?;
            assert!(spot.read().is_err() && spot.replace(b"id: new\n", true).is_err());

            swap(&at)?;
            assert!(Spot::open(&at.join("shop"), &real).is_err());
            assert_eq!(fs::read_to_string(at.join("other/flow.yaml"))?, "id: old\n");
            assert_eq!(fs::read_dir(at.join("shop/was"))?.count(), 1, "nothing is left beside it");
            Ok(())
        }

        #[test]
        fn a_folder_in_the_file_s_place_is_said_to_be_one() -> Outcome {
            let (_dir, at) = shop()?;
            let spot = Spot::open(&at.join("shop"), &at.join("shop/pay"))?;
            assert_matches!(spot.read(), Err(error) if error.kind() == io::ErrorKind::IsADirectory);
            Ok(())
        }

        #[test]
        fn a_file_that_came_meanwhile_is_not_written_over() -> Outcome {
            let (_dir, at) = shop()?;
            let spot = Spot::open(&at.join("shop"), &at.join("shop/pay/flow.yaml"))?;
            assert_matches!(spot.replace(b"id: new\n", false), Err(e) if e.kind() == io::ErrorKind::AlreadyExists);
            // and so with a file system whose rename cannot refuse
            fs::write(at.join("shop/pay/new"), "")?;
            let linked = rustix::fs::linkat(&spot.folder, "new", &spot.folder, &spot.name, AtFlags::empty());
            assert_eq!(linked, Err(rustix::io::Errno::EXIST));
            assert_eq!(fs::read_to_string(at.join("shop/pay/flow.yaml"))?, "id: old\n");
            Ok(())
        }
    }
}

#[cfg(not(unix))]
mod imp {
    use std::path::{Path, PathBuf};
    use std::{fs, io, io::Write as _};

    use delurio_core::sources::{LARGEST, read_at_most};

    use crate::save::{NEW, sweep};

    /// A file's path.
    pub(crate) struct Spot(PathBuf);

    impl Spot {
        /// The place of `real`, which is under `root`.
        pub(crate) fn open(root: &Path, real: &Path) -> io::Result<Self> {
            if real.starts_with(root) { Ok(Self(real.to_owned())) } else { Err(io::ErrorKind::InvalidInput.into()) }
        }

        /// What the file holds.
        pub(crate) fn read(&self) -> io::Result<Vec<u8>> {
            read_at_most(&self.0, LARGEST)
        }

        /// Puts a file with these bytes there, over the one there or where there is none.
        pub(crate) fn replace(&self, bytes: &[u8], over: bool) -> io::Result<()> {
            let folder = self.0.parent().ok_or(io::ErrorKind::InvalidInput)?;
            sweep(folder);
            let mut new = tempfile::Builder::new().prefix(NEW.0).suffix(NEW.1).tempfile_in(folder)?;
            // held while it is written, so that another save does not take it for one left behind
            let _ = new.as_file().try_lock();
            if over {
                new.as_file().set_permissions(fs::metadata(&self.0)?.permissions())?;
            }
            new.write_all(bytes)?;
            new.as_file().sync_all()?;
            if over { new.persist(&self.0) } else { new.persist_noclobber(&self.0) }?;
            Ok(())
        }
    }
}
