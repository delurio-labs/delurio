//! The journal: edits not saved, kept outside the folder so that they outlive the app, however it ends. It holds an
//! entry for each file with such edits, and none for any other.
//!
//! An entry is written whole and renamed into place, so a process that dies on the way leaves the one before. It holds
//! what the file was when the person began, not only their text: that is how a change made to the file meanwhile is
//! seen when the edits come back.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{File, Place, save};

/// A file's edits that are not saved.
#[derive(Clone, Debug)]
pub struct Edits {
    /// The file as the person last knew it on disk.
    pub known: File,
    /// Its text with the edits.
    pub text: Arc<str>,
    /// When it was last edited.
    pub at: SystemTime,
}

/// Where edits are kept. Every write is made on a thread of its own, one after the other, and of several asked for one
/// file while it is busy only the last is made. A clone is the same journal.
#[derive(Clone, Debug)]
pub struct Journal(Arc<Handle>);

/// Ends the thread with the last clone, once it has written what was asked of it.
#[derive(Debug)]
struct Handle(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    folder: PathBuf,
    work: Mutex<Work>,
    asked: Condvar,
    done: Condvar,
}

#[derive(Debug, Default)]
struct Work {
    /// What to do, the oldest first, one for an entry.
    waiting: Vec<(String, Job)>,
    /// The entry being written.
    writing: Option<String>,
    /// The entries whose last write failed.
    failed: BTreeSet<String>,
    ended: bool,
}

#[derive(Debug)]
enum Job {
    Keep(Head, Edits),
    Forget,
}

/// The first line of an entry, as JSON. The file's bytes follow, then the text.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Head {
    version: u32,
    /// The folder's path with every link followed.
    folder: String,
    /// The file's path from the folder.
    file: String,
    /// Milliseconds since 1970.
    at: u64,
    /// Whether the file was on disk.
    on_disk: bool,
    /// How many bytes it had.
    bytes: usize,
    /// How many the text has.
    text: usize,
}

/// The form of an entry. One that says another is left alone: a later version of the app wrote it.
const VERSION: u32 = 1;
const SUFFIX: &str = ".edits";
/// The longest first line that is read.
const LONGEST: u64 = 64 << 10;

impl Head {
    fn new(place: &Place, file: &str, edits: &Edits) -> Self {
        let at = edits.at.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        Self {
            version: VERSION,
            folder: folder_of(place),
            file: file.to_owned(),
            at: u64::try_from(at).unwrap_or(u64::MAX),
            on_disk: edits.known.is_on_disk(),
            bytes: edits.known.bytes().len(),
            text: edits.text.len(),
        }
    }
}

impl Journal {
    /// The journal kept in this folder, which is made when it is not there.
    ///
    /// # Errors
    ///
    /// The system's error when the folder cannot be made, or gives no thread.
    pub fn open(folder: PathBuf) -> io::Result<Self> {
        create_private(&folder)?;
        save::sweep(&folder);
        let shared = Arc::new(Shared { folder, work: Mutex::default(), asked: Condvar::new(), done: Condvar::new() });
        let handle = Arc::new(Handle(shared.clone()));
        thread::Builder::new().name("journal".to_owned()).spawn(move || shared.run())?;
        Ok(Self(handle))
    }

    /// Keeps these edits of a file in place of the ones it had. Returns at once.
    pub fn keep(&self, place: &Place, file: &str, edits: Edits) {
        self.ask(name(place, file), Job::Keep(Head::new(place, file, &edits), edits));
    }

    /// Lets go of a file's edits: they are saved, or dropped. Returns at once.
    pub fn forget(&self, place: &Place, file: &str) {
        self.ask(name(place, file), Job::Forget);
    }

    fn ask(&self, name: String, job: Job) {
        let mut work = self.0.0.lock();
        match work.waiting.iter_mut().find(|(waiting, _)| *waiting == name) {
            Some((_, waiting)) => *waiting = job,
            None => work.waiting.push((name, job)),
        }
        self.0.0.asked.notify_one();
    }

    /// Waits until all that was asked is written, or was refused. False when that takes longer than `patience`.
    pub fn settle(&self, patience: Duration) -> bool {
        let is_busy = |work: &mut Work| !work.waiting.is_empty() || work.writing.is_some();
        let waited = self.0.0.done.wait_timeout_while(self.0.0.lock(), patience, is_busy);
        !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
    }

    /// Whether what was last asked for a file is written.
    #[must_use]
    pub fn is_settled(&self, place: &Place, file: &str) -> bool {
        let (name, work) = (name(place, file), self.0.0.lock());
        !work.failed.contains(&name)
            && work.writing.as_ref() != Some(&name)
            && work.waiting.iter().all(|(waiting, _)| *waiting != name)
    }

    /// The edits kept of a folder's files, each with the file's path from the folder, the one last edited at the end.
    /// Edits that are on disk by now are let go of: the app ended between the save and that.
    ///
    /// # Errors
    ///
    /// The system's error when the journal cannot be read. An entry that cannot is left where it is.
    pub fn kept(&self, place: &Place) -> io::Result<Vec<(String, Edits)>> {
        let folder = folder_of(place);
        let mut kept = Vec::new();
        for entry in fs::read_dir(&self.0.0.folder)? {
            let path = entry?.path();
            if !path.to_str().is_some_and(|path| path.ends_with(SUFFIX)) {
                continue;
            }
            let Ok(Some((file, edits))) = read(&path, &folder) else { continue };
            if place.read(&file).is_ok_and(|now| now.text() == &*edits.text) {
                self.forget(place, &file);
            } else {
                kept.push((file, edits));
            }
        }
        kept.sort_by(|(file, a), (other, b)| (a.at, file).cmp(&(b.at, other)));
        Ok(kept)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.0.lock().ended = true;
        self.0.asked.notify_one();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Work> {
        // no panic leaves it half changed
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self) {
        let mut work = self.lock();
        loop {
            if work.waiting.is_empty() {
                if work.ended {
                    return;
                }
                work = self.asked.wait(work).unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            let (name, job) = work.waiting.remove(0);
            work.writing = Some(name.clone());
            drop(work);

            let path = self.folder.join(&name);
            let written = match job {
                Job::Keep(head, edits) => write(&path, &head, &edits),
                Job::Forget => match fs::remove_file(&path) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                    _ => Ok(()),
                },
            };

            work = self.lock();
            work.writing = None;
            if written.is_ok() {
                work.failed.remove(&name);
            } else {
                work.failed.insert(name);
            }
            self.done.notify_all();
        }
    }
}

/// Makes a folder that only the person can look into.
fn create_private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(folder)
}

fn folder_of(place: &Place) -> String {
    place.real.to_string_lossy().into_owned()
}

/// The name of a file's entry. A path can be longer than a name, so it is its digest.
fn name(place: &Place, file: &str) -> String {
    use std::fmt::Write as _;

    let mut digest = Sha256::new();
    digest.update(place.real.as_os_str().as_encoded_bytes());
    // in no path
    digest.update([0]);
    digest.update(file);
    let mut name = String::new();
    for byte in digest.finalize() {
        let _ = write!(name, "{byte:02x}");
    }
    name + SUFFIX
}

fn write(path: &Path, head: &Head, edits: &Edits) -> io::Result<()> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    // on Unix it is the person's alone from the start
    let mut new = tempfile::Builder::new().prefix(save::NEW.0).suffix(save::NEW.1).tempfile_in(folder)?;
    let mut bytes = serde_json::to_vec(head)?;
    bytes.push(b'\n');
    bytes.extend_from_slice(edits.known.bytes());
    bytes.extend_from_slice(edits.text.as_bytes());
    new.write_all(&bytes)?;
    new.as_file().sync_data()?;
    new.persist(path)?;
    Ok(())
}

/// An entry, when it is one of this folder's.
fn read(path: &Path, folder: &str) -> io::Result<Option<(String, Edits)>> {
    let mut entry = BufReader::new(fs::File::open(path)?);
    let mut head = String::new();
    entry.by_ref().take(LONGEST).read_line(&mut head)?;
    let head: Head = serde_json::from_str(&head)?;
    if head.version != VERSION || head.folder != folder {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes)?;
    if head.bytes.checked_add(head.text) != Some(bytes.len()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let text = String::from_utf8(bytes.split_off(head.bytes)).map_err(io::Error::other)?;
    let known = File::new(bytes, None);
    let known = if head.on_disk { known } else { known.deleted() };
    let at = UNIX_EPOCH.checked_add(Duration::from_millis(head.at)).unwrap_or(UNIX_EPOCH);
    Ok(Some((head.file, Edits { known, text: text.into(), at })))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    const LONG: Duration = Duration::from_secs(60);

    /// A journal, and a folder `shop` with a file in it.
    struct Shop {
        dir: tempfile::TempDir,
        place: Place,
        journal: Journal,
    }

    const FLOW: &str = "pay/flow.yaml";

    impl Shop {
        fn new() -> Result<Self, Box<dyn std::error::Error>> {
            let dir = tempfile::tempdir()?;
            fs::create_dir_all(dir.path().join("shop/pay"))?;
            fs::write(dir.path().join("shop").join(FLOW), "id: a\r\n")?;
            let place = Place::of(&dir.path().join("shop"))?;
            let journal = Journal::open(dir.path().join("state/journal"))?;
            Ok(Self { dir, place, journal })
        }

        fn keep(&self, file: &str, text: &str, at: u64) -> io::Result<()> {
            let known = self.place.read(file)?;
            self.journal.keep(&self.place, file, Edits { known, text: text.into(), at: time(at) });
            Ok(())
        }

        /// What a journal opened later finds.
        fn kept(&self) -> io::Result<Vec<(String, Edits)>> {
            assert!(self.journal.settle(LONG), "the journal is still busy");
            let later = Journal::open(self.folder())?;
            let kept = later.kept(&self.place);
            assert!(later.settle(LONG), "the journal is still busy");
            kept
        }

        fn folder(&self) -> PathBuf {
            self.dir.path().join("state/journal")
        }

        fn entries(&self) -> io::Result<usize> {
            Ok(fs::read_dir(self.folder())?.count())
        }
    }

    fn time(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn edits_come_back_with_the_file_they_were_made_to() -> Outcome {
        let shop = Shop::new()?;
        shop.keep(FLOW, "id: ğ\n", 7)?;

        let kept = shop.kept()?;
        let [(file, edits)] = &kept[..] else { panic!("one entry: {kept:?}") };
        assert_eq!((file.as_str(), &*edits.text, edits.at), (FLOW, "id: ğ\n", time(7)));
        assert_eq!((edits.known.bytes(), edits.known.is_on_disk()), (&b"id: a\r\n"[..], true));
        Ok(())
    }

    #[test]
    fn the_last_of_many_edits_is_kept_in_one_entry() -> Outcome {
        let shop = Shop::new()?;
        for at in 0..200 {
            shop.keep(FLOW, &format!("id: {at}\n"), at)?;
        }
        let kept = shop.kept()?;
        assert_eq!(kept.iter().map(|(_, edits)| &*edits.text).collect::<Vec<_>>(), ["id: 199\n"]);
        assert_eq!(shop.entries()?, 1);
        Ok(())
    }

    #[test]
    fn files_come_back_in_the_order_they_were_edited() -> Outcome {
        let shop = Shop::new()?;
        fs::write(shop.place.path().join("a.yaml"), "")?;
        shop.keep("a.yaml", "id: later\n", 9)?;
        shop.keep(FLOW, "id: before\n", 8)?;
        let kept = shop.kept()?;
        assert_eq!(kept.iter().map(|(file, _)| file.as_str()).collect::<Vec<_>>(), [FLOW, "a.yaml"]);
        Ok(())
    }

    #[test]
    fn what_is_let_go_of_does_not_come_back() -> Outcome {
        let shop = Shop::new()?;
        shop.keep(FLOW, "id: b\n", 1)?;
        shop.journal.forget(&shop.place, FLOW);
        // and once more, with nothing there
        shop.journal.forget(&shop.place, FLOW);
        assert!(shop.kept()?.is_empty());
        assert!(shop.journal.is_settled(&shop.place, FLOW));
        assert_eq!(shop.entries()?, 0);
        Ok(())
    }

    #[test]
    fn edits_that_were_saved_before_the_end_do_not_come_back() -> Outcome {
        let shop = Shop::new()?;
        shop.keep(FLOW, "id: b\n", 1)?;
        fs::write(shop.place.path().join(FLOW), "id: b\r\n")?;
        assert!(shop.kept()?.is_empty());
        assert_eq!(shop.entries()?, 0);
        Ok(())
    }

    #[test]
    fn a_deleted_files_text_comes_back_as_one() -> Outcome {
        let shop = Shop::new()?;
        let known = shop.place.read(FLOW)?.deleted();
        fs::remove_file(shop.place.path().join(FLOW))?;
        shop.journal.keep(&shop.place, FLOW, Edits { text: known.text().into(), known, at: time(1) });
        assert!(shop.kept()?.iter().all(|(_, edits)| !edits.known.is_on_disk()));
        assert_eq!(shop.kept()?.len(), 1);
        Ok(())
    }

    #[test]
    fn a_folder_gets_its_own_files_alone() -> Outcome {
        let shop = Shop::new()?;
        fs::create_dir_all(shop.dir.path().join("other/pay"))?;
        fs::write(shop.dir.path().join("other").join(FLOW), "")?;
        let other = Place::of(&shop.dir.path().join("other"))?;
        shop.keep(FLOW, "id: b\n", 1)?;
        assert!(shop.kept()?.len() == 1 && shop.journal.kept(&other)?.is_empty());
        Ok(())
    }

    #[test]
    fn an_entry_that_cannot_be_read_is_left_and_hides_no_other() -> Outcome {
        let shop = Shop::new()?;
        shop.keep(FLOW, "id: b\n", 1)?;
        assert!(shop.journal.settle(LONG));
        let entry = fs::read(shop.folder().join(name(&shop.place, FLOW)))?;
        let later = String::from_utf8(entry.clone())?.replace("\"version\":1", "\"version\":2");
        fs::write(shop.folder().join("later.edits"), later)?;
        fs::write(shop.folder().join("short.edits"), &entry[..entry.len() - 1])?;
        fs::write(shop.folder().join("empty.edits"), "")?;
        assert_eq!(shop.kept()?.len(), 1);
        assert_eq!(shop.entries()?, 4);
        Ok(())
    }

    #[test]
    fn a_write_that_fails_is_known_until_one_does_not() -> Outcome {
        let shop = Shop::new()?;
        // a folder in the entry's place
        let entry = shop.folder().join(name(&shop.place, FLOW));
        fs::create_dir_all(entry.join("full"))?;
        shop.keep(FLOW, "id: b\n", 1)?;
        assert!(shop.journal.settle(LONG));
        assert!(!shop.journal.is_settled(&shop.place, FLOW));

        fs::remove_dir_all(entry)?;
        shop.keep(FLOW, "id: b\n", 1)?;
        assert!(shop.journal.settle(LONG));
        assert!(shop.journal.is_settled(&shop.place, FLOW));
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn only_the_person_can_read_it() -> Outcome {
        use std::os::unix::fs::PermissionsExt as _;

        let shop = Shop::new()?;
        shop.keep(FLOW, "id: b\n", 1)?;
        assert!(shop.journal.settle(LONG));
        let mode = |path: &Path| fs::metadata(path).map(|metadata| metadata.permissions().mode() & 0o777);
        assert_eq!(mode(&shop.folder())?, 0o700);
        assert_eq!(mode(&shop.folder().join(name(&shop.place, FLOW)))?, 0o600);
        Ok(())
    }
}
