//! A crash file, written when the app panics: which versions it is made of, what went wrong and where. It stays on this
//! computer, holds no token, no file's content and no home folder, and is sent nowhere.

use std::{
    backtrace::Backtrace,
    fs::{self, OpenOptions},
    io::{self, Write as _},
    panic::{self, PanicHookInfo},
    path::{Path, PathBuf},
    process, thread,
};

use jiff::Timestamp;
use log::Level;

use crate::{diagnostics, instance, logs, private};

/// How many are kept.
const KEPT: usize = 10;

/// Where this person's crash files are, by the environment.
#[must_use]
pub fn place() -> Option<PathBuf> {
    instance::state_folder().map(|folder| folder.join("crashes"))
}

/// Has every panic from now on write a file in this folder, before it goes on as it would.
pub fn keep_in(folder: PathBuf) {
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        // with no file there is still what the hook before says
        let _ = write(&folder, info);
        before(info);
    }));
}

fn write(folder: &Path, info: &PanicHookInfo<'_>) -> io::Result<()> {
    let message = private::scrubbed(info.payload_as_str().unwrap_or("a panic with no message"));
    let at = info.location().map_or_default(ToString::to_string);
    let at = private::without_homes(&at);
    logs::write_if_free(Level::Error, &format!("panicked at {at}: {message}"));

    instance::create_private(folder)?;
    let now = Timestamp::now();
    let thread = thread::current();
    let text = format!(
        "{}\n{}\nthread: {}\nat: {at}\n\n{message}\n\n{}\n",
        diagnostics::versions(),
        now.strftime("%Y-%m-%dT%H:%M:%SZ"),
        thread.name().unwrap_or("unnamed"),
        private::without_homes(&Backtrace::force_capture().to_string()),
    );
    let name = format!("{}-{}-{}.txt", now.strftime("%Y%m%dT%H%M%S%6f"), process::id(), thread_number());
    write_private(&folder.join(name), &text)?;
    forget_the_oldest(folder)
}

/// Writes a new file that only the person can read, whoever can look into its folder.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}

/// A number of this thread's own, so that two that panic at once write two files.
fn thread_number() -> String {
    format!("{:?}", thread::current().id()).chars().filter(char::is_ascii_digit).collect()
}

fn forget_the_oldest(folder: &Path) -> io::Result<()> {
    let files = fs::read_dir(folder)?.filter_map(|file| Some(file.ok()?.path()));
    let mut files: Vec<_> = files.filter(|path| path.extension().is_some_and(|kind| kind == "txt")).collect();
    // their names begin with when they were written
    files.sort();
    for old in &files[..files.len().saturating_sub(KEPT)] {
        fs::remove_file(old)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn a_file_is_the_person_s_alone_and_never_written_through_a_link() -> io::Result<()> {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let dir = tempfile::tempdir()?;
        let (file, link, other) = (dir.path().join("a.txt"), dir.path().join("b.txt"), dir.path().join("other"));
        write_private(&file, "a panic")?;
        assert_eq!(fs::read_to_string(&file)?, "a panic");
        assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o600);
        symlink(&other, &link)?;
        assert!(write_private(&link, "a panic").is_err() && !other.exists());
        Ok(())
    }

    #[test]
    fn the_newest_are_kept() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        for n in 10..25 {
            fs::write(dir.path().join(format!("{n}.txt")), "")?;
        }
        fs::write(dir.path().join("mine"), "")?;
        forget_the_oldest(dir.path())?;
        assert_eq!(fs::read_dir(dir.path())?.count(), KEPT + 1);
        assert!(dir.path().join("24.txt").exists() && !dir.path().join("14.txt").exists());
        Ok(())
    }
}
