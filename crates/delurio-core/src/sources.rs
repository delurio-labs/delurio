//! Where the checker reads a folder's files from: the disk, or the disk with an editor's unsaved buffers laid over it
//! (the desktop editor's `Sources`). Every read of a project's files goes through here, so a check, a load or a parse
//! run inside `reading` sees each buffer as if it were saved, a file that is only in a buffer as if it were on the
//! disk, and a file deleted in the editor as gone. Four reads stay the disk's: the two commands that write files,
//! `init` and `openapi` (`openapi_export`), read the folder they write to; a kit's font file is binary, no editor's
//! buffer, and whether a link leads out of the kit is the disk's to say; and a coverage report is named on the command
//! line, where it may be a pipe. What delurio writes goes to the disk.
//!
//! The folder may be anyone's. What a name of it leads to is read only when it is a file and not over `LARGEST`, so a
//! pipe or a device keeps no reader waiting, and a walk through its folders goes into none that a link leads to
//! (`is_walked`): a link may lead back up, and two such make a walk without end.
//!
//! The sources belong to a thread, as `parsing_once`'s parse does: `reading(sources, run)` lays them for `run`, and a
//! thread the checker starts takes its parent's (`current`). Outside `reading` every read is the disk's, as it was
//! before this module.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, Read as _};
use std::path::Path;
use std::sync::Arc;

use crate::nodepath;

/// what a path names, following links, as `statSync` sees it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// a socket, a device, a pipe
    Other,
}

/// a project's files as the checker reads them; the paths are the checker's own (`/` separated, as `nodepath` writes
/// them)
pub trait Sources: Send + Sync {
    /// the file's bytes, as `readFileSync(path)` gives them
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;
    /// what is at the path; None when nothing is
    fn kind(&self, path: &str) -> Option<Kind>;
    /// the names in a folder, in no order, as `readdirSync(dir)` gives them
    fn names(&self, dir: &str) -> io::Result<Vec<String>>;
    /// whether the path itself is a link, wherever that leads
    fn is_link(&self, path: &str) -> bool;
}

/// the most bytes a file may have and be read: far over any graph or OpenAPI document, and little enough to hold
pub const LARGEST: u64 = 16 * 1024 * 1024;

/// A file's bytes, when it is a file and has at most `largest` of them.
///
/// # Errors
///
/// The system's error; [`IsADirectory`](io::ErrorKind::IsADirectory) for a folder;
/// [`InvalidInput`](io::ErrorKind::InvalidInput) for a pipe, a socket or a device, which could keep its reader waiting
/// or never end; [`FileTooLarge`](io::ErrorKind::FileTooLarge) for a file over `largest`.
pub fn read_at_most(path: &Path, largest: u64) -> io::Result<Vec<u8>> {
    let there = std::fs::metadata(path)?;
    if there.is_dir() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    if !there.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "it is not a file"));
    }
    let too_large = || io::Error::new(io::ErrorKind::FileTooLarge, format!("it is over {} MiB", largest >> 20));
    if there.len() > largest {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(there.len()).unwrap_or(0));
    // a file may hold more than it says, as those of /proc do, or grow
    std::fs::File::open(path)?.take(largest + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > largest { Err(too_large()) } else { Ok(bytes) }
}

/// the files on the disk
pub struct Disk;

impl Sources for Disk {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        read_at_most(Path::new(path), LARGEST)
    }

    fn kind(&self, path: &str) -> Option<Kind> {
        let m = std::fs::metadata(path).ok()?;
        Some(if m.is_file() {
            Kind::File
        } else if m.is_dir() {
            Kind::Folder
        } else {
            Kind::Other
        })
    }

    fn names(&self, dir: &str) -> io::Result<Vec<String>> {
        Ok(std::fs::read_dir(dir)?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
    }

    fn is_link(&self, path: &str) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink())
    }
}

enum Buffer {
    Text(Arc<str>),
    Gone,
}

/// unsaved buffers laid over other sources (the disk, most often): a buffer's text is its file's, a file only in a
/// buffer is there with the folders that hold it, and a file deleted in the editor is gone. A buffer is named by its
/// path, relative ones from the working directory, so `a/../flow.yaml` and `./flow.yaml` are one buffer.
pub struct Overlay {
    under: Arc<dyn Sources>,
    buffers: BTreeMap<String, Buffer>,
}

impl Overlay {
    /// no buffers yet, over `under`
    pub fn new(under: Arc<dyn Sources>) -> Self {
        Overlay { under, buffers: BTreeMap::new() }
    }

    /// no buffers yet, over the disk
    pub fn on_disk() -> Self {
        Overlay::new(Arc::new(Disk))
    }

    /// the file at `path` reads as `text`, whatever the disk holds
    pub fn put(&mut self, path: &str, text: impl Into<Arc<str>>) {
        self.buffers.insert(key(path), Buffer::Text(text.into()));
    }

    /// the file at `path` is gone, though the disk still holds it
    pub fn delete(&mut self, path: &str) {
        self.buffers.insert(key(path), Buffer::Gone);
    }

    /// the file at `path` reads as the sources under it again (its buffer was saved or closed)
    pub fn forget(&mut self, path: &str) {
        self.buffers.remove(&key(path));
    }

    /// whether a buffer holds a file somewhere under the folder `dir` (keyed)
    fn holds_under(&self, dir: &str) -> bool {
        let prefix = under_prefix(dir);
        self.buffers
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
            .any(|(_, b)| matches!(b, Buffer::Text(_)))
    }
}

impl Sources for Overlay {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        match self.buffers.get(&key(path)) {
            Some(Buffer::Text(text)) => Ok(text.as_bytes().to_vec()),
            // ENOENT, and Windows' ERROR_FILE_NOT_FOUND: the error the disk gives for a file that is not there
            Some(Buffer::Gone) => Err(io::Error::from_raw_os_error(2)),
            None => self.under.read(path),
        }
    }

    fn kind(&self, path: &str) -> Option<Kind> {
        let k = key(path);
        match self.buffers.get(&k) {
            Some(Buffer::Text(_)) => Some(Kind::File),
            Some(Buffer::Gone) => None,
            None => self.under.kind(path).or_else(|| self.holds_under(&k).then_some(Kind::Folder)),
        }
    }

    fn names(&self, dir: &str) -> io::Result<Vec<String>> {
        let k = key(dir);
        let mut names = match self.under.names(dir) {
            Ok(names) => names,
            // a folder that only buffers make
            Err(_) if !self.buffers.contains_key(&k) && self.holds_under(&k) => Vec::new(),
            Err(e) => return Err(e),
        };
        let prefix = under_prefix(&k);
        for (path, buffer) in self.buffers.range(prefix.clone()..).take_while(|(p, _)| p.starts_with(&prefix)) {
            let rest = &path[prefix.len()..];
            let (name, deeper) = rest.split_once('/').map_or((rest, false), |(n, _)| (n, true));
            let listed = names.iter().position(|n| n == name);
            match (buffer, deeper, listed) {
                (Buffer::Text(_), _, None) => names.push(name.to_string()),
                (Buffer::Gone, false, Some(i)) => {
                    names.remove(i);
                }
                _ => {}
            }
        }
        Ok(names)
    }

    fn is_link(&self, path: &str) -> bool {
        self.under.is_link(path)
    }
}

/// a buffer's name: the path made absolute and normal, as `path.resolve` gives it
fn key(path: &str) -> String {
    if std::path::Path::new(path).is_absolute() {
        let n = nodepath::normalize(path);
        match n.strip_suffix('/') {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => n,
        }
    } else {
        nodepath::resolve1(path)
    }
}

/// what every path under the folder `dir` (keyed) starts with
fn under_prefix(dir: &str) -> String {
    if dir.ends_with('/') { dir.to_string() } else { format!("{dir}/") }
}

thread_local! {
    static SOURCES: RefCell<Option<Arc<dyn Sources>>> = const { RefCell::new(None) };
}

/// `run`, with every read of this thread, and of the threads the checker starts for it, from `sources`; the sources
/// before it are back once `run` returns
pub fn reading<T>(sources: Arc<dyn Sources>, run: impl FnOnce() -> T) -> T {
    struct Back(Option<Arc<dyn Sources>>);
    impl Drop for Back {
        fn drop(&mut self) {
            SOURCES.set(self.0.take());
        }
    }
    let _back = Back(SOURCES.replace(Some(sources)));
    run()
}

/// the sources this thread reads, to lay on a thread it starts
#[derive(Clone)]
pub struct Current(Option<Arc<dyn Sources>>);

impl Current {
    /// `run`, reading what the thread that took these read
    pub fn reading<T>(&self, run: impl FnOnce() -> T) -> T {
        match &self.0 {
            Some(sources) => reading(sources.clone(), run),
            None => run(),
        }
    }
}

/// the sources this thread reads now
pub fn current() -> Current {
    Current(SOURCES.with_borrow(Clone::clone))
}

fn with<T>(f: impl FnOnce(&dyn Sources) -> T) -> T {
    match SOURCES.with_borrow(Clone::clone) {
        Some(sources) => f(sources.as_ref()),
        None => f(&Disk),
    }
}

/// `readFileSync(path)`
pub fn read(path: &str) -> io::Result<Vec<u8>> {
    with(|s| s.read(path))
}

/// `readFileSync(path, 'utf8')`: what is not UTF-8 is read as U+FFFD
pub fn read_text(path: &str) -> io::Result<String> {
    read(path).map(|b| match String::from_utf8(b) {
        Ok(text) => text,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    })
}

/// `std::fs::read_to_string`: an error of kind InvalidData where the file is not UTF-8
pub fn read_to_string(path: &str) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// what is at the path, following links; None when nothing is
pub fn kind(path: &str) -> Option<Kind> {
    with(|s| s.kind(path))
}

/// `existsSync(path)`
pub fn exists(path: &str) -> bool {
    kind(path).is_some()
}

/// `statSync(path).isFile()`, false where nothing is
pub fn is_file(path: &str) -> bool {
    kind(path) == Some(Kind::File)
}

/// `statSync(path).isDirectory()`, false where nothing is
pub fn is_dir(path: &str) -> bool {
    kind(path) == Some(Kind::Folder)
}

/// whether a walk through a project's folders goes into `path`: a folder, and not by a link
pub fn is_walked(path: &str) -> bool {
    is_dir(path) && !with(|s| s.is_link(path))
}

/// `readdirSync(dir)`: the names in a folder, in no order
pub fn names(dir: &str) -> io::Result<Vec<String>> {
    with(|s| s.names(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a folder in memory, as the disk would hold it: `/p/a.yaml`, `/p/sub/b.yaml`, `/p/日本語/ğüşıİ.yaml`
    struct Memory(BTreeMap<String, &'static str>);

    impl Memory {
        fn folder() -> Arc<dyn Sources> {
            let files = [("/p/a.yaml", "a"), ("/p/sub/b.yaml", "b"), ("/p/日本語/ğüşıİ.yaml", "ç")];
            Arc::new(Memory(files.into_iter().map(|(p, t)| (p.to_string(), t)).collect()))
        }
    }

    impl Sources for Memory {
        fn read(&self, path: &str) -> io::Result<Vec<u8>> {
            self.0.get(path).map(|t| t.as_bytes().to_vec()).ok_or_else(|| io::ErrorKind::NotFound.into())
        }
        fn kind(&self, path: &str) -> Option<Kind> {
            if self.0.contains_key(path) {
                return Some(Kind::File);
            }
            let prefix = under_prefix(path);
            self.0.keys().any(|k| k.starts_with(&prefix)).then_some(Kind::Folder)
        }
        fn names(&self, dir: &str) -> io::Result<Vec<String>> {
            if self.kind(dir) != Some(Kind::Folder) {
                return Err(io::ErrorKind::NotFound.into());
            }
            let prefix = under_prefix(dir);
            let mut out: Vec<String> = Vec::new();
            for k in self.0.keys().filter_map(|k| k.strip_prefix(&prefix)) {
                let name = k.split('/').next().unwrap_or(k).to_string();
                if !out.contains(&name) {
                    out.push(name);
                }
            }
            Ok(out)
        }
        fn is_link(&self, _: &str) -> bool {
            false
        }
    }

    fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names
    }

    fn text(s: &dyn Sources, path: &str) -> Option<String> {
        s.read(path).ok().map(|b| String::from_utf8(b).expect("UTF-8"))
    }

    #[test]
    fn a_buffer_reads_over_what_is_under_it() {
        let mut o = Overlay::new(Memory::folder());
        assert_eq!(text(&o, "/p/a.yaml").as_deref(), Some("a"));
        o.put("/p/a.yaml", "unsaved");
        assert_eq!(text(&o, "/p/a.yaml").as_deref(), Some("unsaved"));
        assert_eq!(o.kind("/p/a.yaml"), Some(Kind::File));
        assert_eq!(sorted(o.names("/p").unwrap()), ["a.yaml", "sub", "日本語"]);
        o.forget("/p/a.yaml");
        assert_eq!(text(&o, "/p/a.yaml").as_deref(), Some("a"));
    }

    #[test]
    fn a_file_only_in_a_buffer_is_there_with_its_folders() {
        let mut o = Overlay::new(Memory::folder());
        o.put("/p/yeni akış/日本/flow.yaml", "new");
        assert_eq!(text(&o, "/p/yeni akış/日本/flow.yaml").as_deref(), Some("new"));
        assert_eq!(o.kind("/p/yeni akış"), Some(Kind::Folder));
        assert_eq!(o.kind("/p/yeni akış/日本"), Some(Kind::Folder));
        assert_eq!(o.kind("/p/yeni"), None);
        assert_eq!(sorted(o.names("/p").unwrap()), ["a.yaml", "sub", "yeni akış", "日本語"]);
        assert_eq!(o.names("/p/yeni akış").unwrap(), ["日本"]);
        assert_eq!(o.names("/p/yeni akış/日本").unwrap(), ["flow.yaml"]);
        // a buffer beside a file on the disk is listed once
        o.put("/p/sub/b.yaml", "b, unsaved");
        o.put("/p/sub/c.yaml", "c");
        assert_eq!(sorted(o.names("/p/sub").unwrap()), ["b.yaml", "c.yaml"]);
        // a folder no buffer makes is no more there than before
        assert_eq!(o.names("/p/none").unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_deleted_file_is_gone() {
        let mut o = Overlay::new(Memory::folder());
        o.delete("/p/sub/b.yaml");
        assert_eq!(o.read("/p/sub/b.yaml").unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(o.kind("/p/sub/b.yaml"), None);
        assert_eq!(o.names("/p/sub").unwrap(), Vec::<String>::new());
        // its folder stays, empty, as the disk keeps it once the file is deleted there
        assert_eq!(o.kind("/p/sub"), Some(Kind::Folder));
        // a file that is only in a buffer and then deleted is gone too
        o.put("/p/new.yaml", "new");
        o.delete("/p/new.yaml");
        assert_eq!(o.kind("/p/new.yaml"), None);
        assert_eq!(sorted(o.names("/p").unwrap()), ["a.yaml", "sub", "日本語"]);
    }

    #[test]
    fn a_buffer_is_named_by_its_normal_path() {
        let mut o = Overlay::new(Memory::folder());
        o.put("/p/日本語/../日本語/./ğüşıİ.yaml", "düzenlendi");
        assert_eq!(text(&o, "/p/日本語/ğüşıİ.yaml").as_deref(), Some("düzenlendi"));
        o.put("/p/sub/c.yaml", "c");
        assert_eq!(sorted(o.names("/p/sub/").unwrap()), ["b.yaml", "c.yaml"]);
        // a relative path is the working directory's
        let cwd = nodepath::cwd();
        o.put("yerel/ğ.yaml", "x");
        assert_eq!(text(&o, &format!("{cwd}/yerel/ğ.yaml")).as_deref(), Some("x"));
        assert_eq!(text(&o, "./yerel/ğ.yaml").as_deref(), Some("x"));
    }

    #[test]
    fn the_sources_are_the_threads_and_its_childrens() {
        let path = "/p/日本語/ğüşıİ.yaml";
        let mut o = Overlay::new(Memory::folder());
        o.put(path, "tampon");
        let o: Arc<dyn Sources> = Arc::new(o);
        // outside `reading`, the disk, where /p is not
        assert!(!exists(path));
        reading(o.clone(), || {
            assert_eq!(read_text(path).unwrap(), "tampon");
            let from = current();
            let seen = std::thread::scope(|s| {
                let plain = s.spawn(|| exists(path)).join().unwrap();
                let carried = s.spawn(|| from.reading(|| read_text(path).ok())).join().unwrap();
                (plain, carried)
            });
            assert_eq!(seen, (false, Some("tampon".to_string())));
            // a `reading` inside another gives the outer one back when it returns
            reading(Arc::new(Disk), || assert!(!exists(path)));
            assert!(exists(path));
        });
        assert!(!exists(path));
    }

    #[test]
    fn the_disk_reads_as_std_fs_does() {
        let dir = std::env::temp_dir().join(format!("delurio-sources-ğüşıİ-日本語-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("klasör")).unwrap();
        std::fs::write(dir.join("ğ.yaml"), [b'a', 0xff, b'b']).unwrap();
        let dir = dir.to_string_lossy().into_owned();
        let file = format!("{dir}/ğ.yaml");
        assert_eq!(kind(&dir), Some(Kind::Folder));
        assert_eq!(kind(&file), Some(Kind::File));
        assert_eq!(kind(&format!("{dir}/yok")), None);
        assert_eq!(sorted(names(&dir).unwrap()), ["klasör", "ğ.yaml"]);
        // what is not UTF-8 reads as U+FFFD, as readFileSync(file, 'utf8') reads it; read_to_string refuses it
        assert_eq!(read_text(&file).unwrap(), "a\u{fffd}b");
        assert_eq!(read_to_string(&file).unwrap_err().kind(), io::ErrorKind::InvalidData);
        // a deleted buffer fails as a missing file does on the disk, so `read_error` words it alike
        let missing = format!("{dir}/yok");
        let mut o = Overlay::on_disk();
        o.delete(&file);
        let on_disk = std::fs::read(&missing).unwrap_err();
        let in_buffer = o.read(&file).unwrap_err();
        assert_eq!((in_buffer.kind(), in_buffer.raw_os_error()), (on_disk.kind(), on_disk.raw_os_error()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_file_of_a_bounded_size_is_read() {
        let dir = std::env::temp_dir().join(format!("delurio-sources-bounded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("flow.yaml");
        std::fs::write(&file, "12345678").unwrap();
        assert_eq!(read_at_most(&file, 8).unwrap(), b"12345678");
        assert_eq!(read_at_most(&file, 7).unwrap_err().kind(), io::ErrorKind::FileTooLarge);
        std::fs::File::options().write(true).open(&file).unwrap().set_len(LARGEST + 1).unwrap();
        assert_eq!(read(&file.to_string_lossy()).unwrap_err().to_string(), "it is over 16 MiB");
        assert_eq!(read(&dir.to_string_lossy()).unwrap_err().kind(), io::ErrorKind::IsADirectory);
        #[cfg(unix)]
        {
            let pipe = dir.join("pipe.yaml");
            assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
            // each would keep whoever opens it waiting, or never end
            for endless in [&*pipe.to_string_lossy(), "/dev/zero"] {
                assert_eq!(read(endless).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{endless}");
            }
        }
        // a file that says it is empty, and is not
        #[cfg(target_os = "linux")]
        assert_eq!(read_at_most(Path::new("/proc/self/status"), 8).unwrap_err().kind(), io::ErrorKind::FileTooLarge);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
