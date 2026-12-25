//! Says when a folder changes on disk. What changed is read again by whoever asked: an event is a reason to look, never
//! the news itself.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use notify::event::{EventKind, EventKindMask, ModifyKind};
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::{Place, save};

/// What a [`Watch`] saw.
#[derive(Debug)]
#[non_exhaustive]
pub enum Seen {
    /// These changed: files, or folders with all that they hold.
    Changed(Vec<PathBuf>),
    /// Changes in some of the folder go unseen: the system gives no more watches, or has none.
    Blind(notify::Error),
}

enum Said {
    Event(notify::Result<notify::Event>),
    Folder(PathBuf),
    End,
}

/// Watches a folder for as long as it lives. The folders no graph is in are left out: git's own, `node_modules`, and
/// caches that say they are one (`CACHEDIR.TAG`), as Cargo's `target` does.
#[derive(Debug)]
pub struct Watch {
    tell: Sender<Said>,
}

/// A change is told once nothing else has changed for this long, so that files written one after the other come at once.
const QUIET: Duration = Duration::from_millis(80);
/// And after this long whatever else changes.
const LONGEST: Duration = Duration::from_millis(500);

impl Watch {
    /// Watches the folder from a thread of its own, which `see` is called on. The first call names the whole folder,
    /// once it is watched: what changed before that is not told apart.
    ///
    /// # Errors
    ///
    /// The system's error when it gives no thread.
    pub fn new(place: &Place, see: impl FnMut(Seen) + Send + 'static) -> io::Result<Self> {
        let (tell, said) = channel();
        let (root, events) = (place.real.clone(), tell.clone());
        thread::Builder::new().name("watch".to_owned()).spawn(move || run(&root, events, &said, see))?;
        Ok(Self { tell })
    }

    /// Watches the files of one more folder: one that a link leads to.
    pub fn add(&self, folder: PathBuf) {
        // with its thread gone there is nobody to tell
        let _ = self.tell.send(Said::Folder(folder));
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.tell.send(Said::End);
    }
}

fn run(root: &Path, events: Sender<Said>, said: &Receiver<Said>, mut see: impl FnMut(Seen)) {
    // reading a file is no change to it: were it told, looking at one would be a reason to look again
    let config = Config::default().with_event_kinds(EventKindMask::CORE).with_follow_symlinks(false);
    let tell = move |event| {
        let _ = events.send(Said::Event(event));
    };
    let mut watcher = match RecommendedWatcher::new(tell, config) {
        Ok(watcher) => watcher,
        Err(error) => return see(Seen::Blind(error)),
    };
    if let Err(error) = follow(&mut watcher, root) {
        see(Seen::Blind(error));
    }
    see(Seen::Changed(vec![root.to_owned()]));

    let mut changed = Vec::new();
    while let Ok(first) = said.recv() {
        if !take(first, root, &mut watcher, &mut changed, &mut see) {
            return;
        }
        let latest = Instant::now() + LONGEST;
        while !changed.is_empty() {
            let wait = QUIET.min(latest.saturating_duration_since(Instant::now()));
            match said.recv_timeout(wait) {
                Ok(next) => {
                    if !take(next, root, &mut watcher, &mut changed, &mut see) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => see(Seen::Changed(std::mem::take(&mut changed))),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// Adds what an event says to `changed`. False at the end.
fn take(
    said: Said,
    root: &Path,
    watcher: &mut RecommendedWatcher,
    changed: &mut Vec<PathBuf>,
    see: &mut impl FnMut(Seen),
) -> bool {
    let event = match said {
        Said::End => return false,
        Said::Folder(folder) => {
            match watcher.watch(&folder, RecursiveMode::NonRecursive) {
                Ok(()) => changed.push(folder),
                Err(error) => see(Seen::Blind(error)),
            }
            return true;
        }
        Said::Event(Ok(event)) => event,
        Said::Event(Err(error)) => {
            see(Seen::Blind(error));
            return true;
        }
    };
    if event.need_rescan() {
        // the system dropped events: anything may have changed
        changed.push(root.to_owned());
    }
    let may_be_new = matches!(event.kind, EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_)));
    for path in event.paths {
        if path.file_name().is_some_and(save::is_new) || changed.contains(&path) {
            continue;
        }
        if may_be_new
            && one_by_one()
            && path.strip_prefix(root).is_ok_and(|path| !path.iter().any(|name| name == ".git"))
            && is_folder(&path)
            && let Err(error) = follow(watcher, &path)
        {
            see(Seen::Blind(error));
        }
        changed.push(path);
    }
    true
}

/// Whether the system watches one folder at a time, so that every one within it needs a watch.
fn one_by_one() -> bool {
    cfg!(any(target_os = "linux", target_os = "android"))
}

fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// Watches a folder and those within it. Ends with the first error, the others watched all the same.
fn follow(watcher: &mut RecommendedWatcher, folder: &Path) -> notify::Result<()> {
    if !one_by_one() {
        return watcher.watch(folder, RecursiveMode::Recursive);
    }
    let mut failed = Ok(());
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        if is_left_out(&folder) {
            continue;
        }
        // before it is read, so that a folder made meanwhile is either read or told
        match watcher.watch(&folder, RecursiveMode::NonRecursive) {
            Ok(()) => {}
            Err(error) if matches!(error.kind, notify::ErrorKind::PathNotFound) => continue,
            Err(error) if matches!(error.kind, notify::ErrorKind::MaxFilesWatch) => return Err(error),
            Err(error) => failed = failed.and(Err(error)),
        }
        let entries = fs::read_dir(&folder).into_iter().flatten().flatten();
        folders.extend(entries.filter(|e| e.file_type().is_ok_and(|kind| kind.is_dir())).map(|e| e.path()));
    }
    failed
}

pub(crate) fn is_left_out(folder: &Path) -> bool {
    folder.file_name().is_some_and(|name| name == ".git" || name == "node_modules")
        || folder.join("CACHEDIR.TAG").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder being watched, and what was seen of it.
    struct Watched {
        dir: tempfile::TempDir,
        place: Place,
        seen: Receiver<Seen>,
        watch: Watch,
    }

    /// Longer than any system takes to tell a change, also when it is busy.
    const LONG: Duration = Duration::from_secs(30);

    impl Watched {
        /// Watches a folder that `fill` made ready.
        fn new(fill: impl FnOnce(&Path) -> io::Result<()>) -> Result<Self, Box<dyn std::error::Error>> {
            let dir = tempfile::tempdir()?;
            let shop = dir.path().join("shop");
            fs::create_dir(&shop)?;
            fill(&shop)?;
            let place = Place::of(&shop)?;
            let (tell, seen) = channel();
            let watch = Watch::new(&place, move |seen| {
                let _ = tell.send(seen);
            })?;
            let this = Self { dir, place, seen, watch };
            this.wait_for("");
            Ok(this)
        }

        fn path(&self, path: &str) -> PathBuf {
            if path.is_empty() { self.place.real.clone() } else { self.place.real.join(path) }
        }

        /// Waits until this path is told, and gives all that was told up to then.
        fn wait_for(&self, path: &str) -> Vec<PathBuf> {
            let (path, until) = (self.path(path), Instant::now() + LONG);
            let mut all = Vec::new();
            while !all.contains(&path) {
                match self.seen.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Ok(Seen::Changed(paths)) => all.extend(paths),
                    other => panic!("{} was not told: {other:?} after {all:?}", path.display()),
                }
            }
            all
        }
    }

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_file_written_replaced_or_deleted_is_told() -> Outcome {
        let shop = Watched::new(|shop| {
            fs::create_dir_all(shop.join("cafe/pay"))?;
            fs::write(shop.join("cafe/pay/flow.yaml"), "id: a\n")
        })?;
        let flow = shop.path("cafe/pay/flow.yaml");
        fs::write(&flow, "id: b\n")?;
        shop.wait_for("cafe/pay/flow.yaml");
        // as editors and git do
        fs::write(shop.path("new"), "id: c\n")?;
        shop.wait_for("new");
        fs::rename(shop.path("new"), &flow)?;
        shop.wait_for("cafe/pay/flow.yaml");
        fs::remove_file(&flow)?;
        shop.wait_for("cafe/pay/flow.yaml");
        Ok(())
    }

    #[test]
    fn a_folder_made_later_is_watched_too() -> Outcome {
        let shop = Watched::new(|_| Ok(()))?;
        for _ in 0..2 {
            fs::create_dir_all(shop.path("cafe/pay"))?;
            shop.wait_for("cafe");
            // told once it is watched, so what is written from now on is seen
            fs::write(shop.path("cafe/pay/flow.yaml"), "id: a\n")?;
            shop.wait_for("cafe/pay/flow.yaml");
            // and the same once more, after all of it was deleted
            fs::remove_dir_all(shop.path("cafe"))?;
            shop.wait_for("cafe");
        }
        fs::create_dir_all(shop.dir.path().join("beside/order"))?;
        fs::rename(shop.dir.path().join("beside"), shop.path("moved"))?;
        shop.wait_for("moved");
        fs::write(shop.path("moved/order/flow.yaml"), "id: a\n")?;
        shop.wait_for("moved/order/flow.yaml");
        Ok(())
    }

    #[test]
    fn a_save_tells_the_file_and_not_the_one_it_was_written_as() -> Outcome {
        let shop = Watched::new(|shop| fs::write(shop.join("flow.yaml"), "id: a\n"))?;
        let file = shop.place.read("flow.yaml")?;
        shop.place.save("flow.yaml", &file, "id: b\n")?;
        let told = shop.wait_for("flow.yaml");
        assert!(!told.iter().any(|path| path.file_name().is_some_and(save::is_new)), "{told:?}");
        Ok(())
    }

    #[test]
    fn reading_a_file_tells_nothing() -> Outcome {
        let shop = Watched::new(|shop| fs::write(shop.join("flow.yaml"), "id: a\n"))?;
        // a Mac also tells what was written just before the watch began: past this, that is over
        fs::write(shop.path("before"), "")?;
        shop.wait_for("before");
        shop.place.read("flow.yaml")?;
        fs::write(shop.path("after"), "")?;
        assert!(!shop.wait_for("after").contains(&shop.path("flow.yaml")));
        Ok(())
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn what_holds_no_graph_is_left_out() -> Outcome {
        let shop = Watched::new(|shop| {
            for folder in [".git", "node_modules/a", "target/debug"] {
                fs::create_dir_all(shop.join(folder))?;
            }
            fs::write(shop.join("target/CACHEDIR.TAG"), "")
        })?;
        for file in [".git/index", "node_modules/a/flow.yaml", "target/debug/flow.yaml", "after"] {
            fs::write(shop.path(file), "")?;
        }
        assert_eq!(shop.wait_for("after"), [shop.path("after")]);
        Ok(())
    }

    #[test]
    fn a_folder_outside_is_watched_when_asked_for() -> Outcome {
        let shop = Watched::new(|_| Ok(()))?;
        let beside = fs::canonicalize(shop.dir.path())?.join("beside");
        fs::create_dir(&beside)?;
        shop.watch.add(beside.clone());
        // an absolute path stands for itself
        shop.wait_for(beside.to_str().ok_or("a path in Unicode")?);
        let flow = beside.join("flow.yaml");
        fs::write(&flow, "id: a\n")?;
        shop.wait_for(flow.to_str().ok_or("a path in Unicode")?);
        Ok(())
    }

    #[test]
    fn it_ends_with_its_watch() -> Outcome {
        let shop = Watched::new(|_| Ok(()))?;
        drop(shop.watch);
        // the sender goes with the thread
        while shop.seen.recv_timeout(LONG).is_ok() {}
        assert_eq!(shop.seen.recv_timeout(LONG).err(), Some(RecvTimeoutError::Disconnected));
        Ok(())
    }
}
