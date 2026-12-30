//! The files of the record: made for the person's account alone, written by one process at a time, and never left with
//! half a line that a reader could take for a whole one.

use std::fs::{DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a writer waits for another. A write takes milliseconds; one that is stopped in the middle must not hold up
/// every agent on the machine (D:record-stops-nothing).
const PATIENCE: Duration = Duration::from_secs(2);

/// The folder, made or put right so that its person's account alone enters it. On Windows the person's own folder gives
/// it that.
pub(crate) fn make_folder(folder: &Path) -> io::Result<()> {
    let mut make = DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(folder)?;
    keep_private(folder, 0o700)
}

/// takes from everyone else what an older program or a copy gave them
fn keep_private(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path)?.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

fn private(open: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(open, 0o600);
    open
}

/// Held while a file of the record is written, and let go as it is dropped.
pub(crate) fn lock(path: &Path) -> io::Result<File> {
    let file = private(OpenOptions::new().create(true).truncate(false).write(true)).open(path)?;
    let since = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::Error(why)) => return Err(why),
            Err(TryLockError::WouldBlock) if since.elapsed() >= PATIENCE => {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "another program is writing it"));
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// The file whole; nothing where there is none.
pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    match std::fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        read => read,
    }
}

/// Adds whole lines, with the file's lock held. What a writer that died left of a line is closed first, so it spoils no
/// line but its own; what this one cannot write whole, as on a full disk, it takes back.
pub(crate) fn append(path: &Path, lines: &str) -> io::Result<()> {
    let mut file = private(OpenOptions::new().create(true).truncate(false).read(true).write(true)).open(path)?;
    keep_private(path, 0o600)?;
    let end = file.seek(SeekFrom::End(0))?;
    let mut last = *b"\n";
    if end > 0 {
        file.seek(SeekFrom::Start(end - 1))?;
        file.read_exact(&mut last)?;
    }
    let lines = if last == *b"\n" { lines.to_string() } else { format!("\n{lines}") };
    file.write_all(lines.as_bytes()).inspect_err(|_| {
        // the first error is the one to tell; a rest that stays is closed by the next writer
        let _ = file.set_len(end);
    })
}

/// Puts a whole new file in the old one's place, with its lock held: a reader has the old or the new, never a half.
pub(crate) fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let next = next(path);
    remove(&next)?;
    let written = || {
        let mut file = private(OpenOptions::new().create_new(true).write(true)).open(&next)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&next, path)
    };
    written().inspect_err(|_| {
        let _ = remove(&next);
    })
}

/// where a file is written anew
fn next(path: &Path) -> PathBuf {
    path.with_extension("jsonl.next")
}

/// Takes the file away, and what a writer that died left of a new one.
pub(crate) fn erase(path: &Path) -> io::Result<()> {
    remove(path)?;
    remove(&next(path))
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
