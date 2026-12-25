//! The app's log: one file on this computer, and the one before it. What GPUI and the libraries under it say goes there
//! too, when something is wrong. A line holds no token, no file's content and no home folder, and
//! nothing here opens a connection.

use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, BufRead as _, BufReader, Write as _},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, TryLockError},
};

use jiff::Timestamp;
use log::{Level, LevelFilter, Metadata, Record};

use crate::{instance, private};

/// How large the file grows before the next one is begun.
const LARGEST: u64 = 1024 * 1024;

/// How much of one message is kept.
const LONGEST: usize = 500;

const NAME: &str = "desktop.log";
const BEFORE: &str = "desktop.1.log";

static LOG: OnceLock<Log> = OnceLock::new();

struct Log {
    folder: PathBuf,
    /// The file and its size; none when it cannot be written.
    file: Mutex<Option<(File, u64)>>,
}

/// Where this person's log is, by the environment.
#[must_use]
pub fn place() -> Option<PathBuf> {
    instance::state_folder().map(|folder| folder.join("log"))
}

/// Keeps the log in this folder until the process ends. The first call counts.
///
/// # Errors
///
/// The system's error when the file cannot be written there.
pub fn keep_in(folder: PathBuf) -> io::Result<()> {
    instance::create_private(&folder)?;
    let file = Mutex::new(Some(open(&folder)?));
    let log = LOG.get_or_init(|| Log { folder, file });
    // another logger, a test's, may be there already
    if log::set_logger(log).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
    Ok(())
}

/// The log's last lines, oldest first. None when no log is kept.
pub(crate) fn last_lines(count: usize) -> Vec<String> {
    LOG.get().map_or_default(|log| log.last_lines(count))
}

/// Writes a line from a thread that panicked, which may have been writing one.
pub(crate) fn write_if_free(level: Level, message: &str) {
    if let Some(log) = LOG.get() {
        let mut file = match log.file.try_lock() {
            Ok(file) => file,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        log.write_to(&mut file, &line(level, "delurio_desktop", message));
    }
}

fn open(folder: &Path) -> io::Result<(File, u64)> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(folder.join(NAME))?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

/// A message on one line, with when it was said and by what.
fn line(level: Level, from: &str, message: &str) -> String {
    // cut only once it is scrubbed: half a token is not known for one
    let message = private::scrubbed(message);
    let mut words = message.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((end, _)) = words.char_indices().nth(LONGEST) {
        words.truncate(end);
        words.push('…');
    }
    format!("{} {level} {from}: {words}\n", Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ"))
}

impl Log {
    fn write_to(&self, file: &mut Option<(File, u64)>, line: &str) {
        if file.as_ref().is_some_and(|(_, size)| *size >= LARGEST) {
            // closed first: Windows renames no open file
            *file = None;
            let moved = fs::rename(self.folder.join(NAME), self.folder.join(BEFORE));
            *file = moved.and_then(|()| open(&self.folder)).ok();
        }
        if let Some((to, size)) = file
            && to.write_all(line.as_bytes()).is_ok()
        {
            *size += line.len() as u64;
        }
    }

    fn last_lines(&self, count: usize) -> Vec<String> {
        let mut last = VecDeque::with_capacity(count);
        for name in [BEFORE, NAME] {
            let Ok(file) = File::open(self.folder.join(name)) else { continue };
            for line in BufReader::new(file).split(b'\n').map_while(Result::ok) {
                if last.len() == count {
                    last.pop_front();
                }
                last.push_back(String::from_utf8_lossy(&line).into_owned());
            }
        }
        last.into()
    }
}

impl log::Log for Log {
    fn enabled(&self, of: &Metadata<'_>) -> bool {
        let is_own = of.target().starts_with("delurio");
        of.level() <= if is_own { Level::Info } else { Level::Warn }
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            let line = line(record.level(), record.target(), &record.args().to_string());
            let mut file = self.file.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            self.write_to(&mut file, &line);
        }
    }

    // each line is written at once
    fn flush(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log() -> (tempfile::TempDir, Log) {
        let dir = tempfile::tempdir().expect("a folder");
        let file = Mutex::new(Some(open(dir.path()).expect("a file in it")));
        let log = Log { folder: dir.path().to_owned(), file };
        (dir, log)
    }

    fn write(log: &Log, target: &str, level: Level, message: &str) {
        log::Log::log(log, &Record::builder().target(target).level(level).args(format_args!("{message}")).build());
    }

    #[test]
    fn a_message_is_one_line_and_holds_nothing_private() {
        let (_dir, log) = log();
        write(&log, "delurio_desktop::x", Level::Info, "read /home/ali/shop\nholds `id: pay` token=abc");
        write(&log, "delurio_desktop::x", Level::Warn, &"long ".repeat(400));
        let lines = log.last_lines(9);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("Z INFO delurio_desktop::x: read ~/shop holds \"…\" token=<secret>"), "{lines:?}");
        assert!(lines[1].ends_with('…') && lines[1].chars().count() < LONGEST + 80, "{lines:?}");
    }

    #[test]
    fn others_are_heard_only_when_something_is_wrong() {
        let (_dir, log) = log();
        write(&log, "gpui::window", Level::Info, "drawn");
        write(&log, "gpui::window", Level::Error, "lost");
        write(&log, "delurio_desktop", Level::Debug, "small");
        assert_eq!(log.last_lines(9).len(), 1);
    }

    #[test]
    fn a_full_file_is_followed_by_another_and_one_before_it_is_kept() {
        let (dir, log) = log();
        for turn in ["first", "second", "third"] {
            write(&log, "delurio", Level::Info, turn);
            log.file.lock().expect("no thread panicked").as_mut().expect("it is open").1 = LARGEST;
        }
        let read = |name: &str| fs::read_to_string(dir.path().join(name)).expect("it is there");
        assert!(read(NAME).ends_with("third\n") && read(BEFORE).ends_with("second\n"));
        assert_eq!(fs::read_dir(dir.path()).expect("the folder").count(), 2);
        let last = log.last_lines(2);
        assert!(last[0].ends_with("second") && last[1].ends_with("third"), "{last:?}");
    }

    #[test]
    #[cfg(unix)]
    fn only_the_person_can_read_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, _log) = log();
        let mode = fs::metadata(dir.path().join(NAME)).expect("it is there").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
