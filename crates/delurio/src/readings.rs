//! The readings `delurio cite` keeps (SPEC.md §16, The reading): that a session was given a clause. One JSON line each,
//! in the person's own state folder and readable by their account alone; nothing here is ever sent. A line holds the
//! session, the clause's graph, kind, name and digest, and the time: no text, no command, no file. A reading older than
//! 90 days is erased the next time `cite` runs.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

const FILE: &str = "readings.jsonl";
const KEPT_SECONDS: u64 = 90 * 24 * 60 * 60;

/// the variables by which the agent programs delurio knows name their session, in the order they are looked at after
/// `DELURIO_SESSION` (README.md lists them)
const SESSIONS: [&str; 3] = ["DELURIO_SESSION", "CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"];

/// the session a reading is kept for: the one given, or else the environment's; None in a person's own terminal
pub fn session(given: Option<&str>) -> Option<String> {
    let named = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    given.and_then(named).or_else(|| SESSIONS.iter().find_map(|name| named(&std::env::var(name).ok()?)))
}

/// what a reading says was read
pub struct Clause<'a> {
    pub graph: &'a str,
    pub kind: &'a str,
    pub name: &'a str,
    pub digest: &'a str,
}

/// the person's state folder for delurio, as the desktop's: `$XDG_STATE_HOME/delurio` (`~/.local/state/delurio`),
/// `~/Library/Application Support/delurio` on macOS, `%LOCALAPPDATA%\delurio` on Windows
fn state_folder() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = |folder: &str| std::env::home_dir().map(|h| h.join(folder));
    let base = if cfg!(windows) {
        set("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        home("Library/Application Support")
    } else {
        set("XDG_STATE_HOME").or_else(|| home(".local/state"))
    };
    base.map(|b| b.join("delurio"))
}

/// This person's readings on this machine.
pub struct Readings {
    folder: PathBuf,
}

impl Readings {
    /// # Errors
    /// When the environment names no folder for them.
    pub fn of_environment() -> io::Result<Self> {
        let folder = state_folder().ok_or_else(|| io::Error::other("this account has no home folder"))?;
        Ok(Self { folder })
    }

    /// Keeps that a session was given these clauses.
    ///
    /// # Errors
    /// When the record cannot be written.
    pub fn keep(&self, session: &str, clauses: &[Clause<'_>]) -> io::Result<()> {
        self.keep_at(session, clauses, now())
    }

    fn keep_at(&self, session: &str, clauses: &[Clause<'_>], at: u64) -> io::Result<()> {
        let mut make = std::fs::DirBuilder::new();
        make.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&self.folder)?;
        let _held = self.lock()?;
        self.erase_before(at.saturating_sub(KEPT_SECONDS))?;
        let mut lines = String::new();
        for c in clauses {
            let line = json!({
                "session": session, "graph": c.graph, "kind": c.kind, "name": c.name, "digest": c.digest, "at": at,
            });
            lines.push_str(&format!("{line}\n"));
        }
        private(OpenOptions::new().create(true).append(true)).open(self.file())?.write_all(lines.as_bytes())
    }

    /// Erases what is older than 90 days, where there is a record: a run that keeps nothing does it too.
    ///
    /// # Errors
    /// When the record cannot be read or written.
    pub fn erase_old(&self) -> io::Result<()> {
        if !self.file().exists() {
            return Ok(());
        }
        let _held = self.lock()?;
        self.erase_before(now().saturating_sub(KEPT_SECONDS))
    }

    fn file(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    /// held while the record is written, as two sessions may ask at once
    fn lock(&self) -> io::Result<File> {
        let lock = self.folder.join("readings.lock");
        let file = private(OpenOptions::new().create(true).truncate(false).write(true)).open(lock)?;
        file.lock()?;
        Ok(file)
    }

    fn erase_before(&self, oldest: u64) -> io::Result<()> {
        let file = match File::open(self.file()) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        // a line this release cannot read has no time it can be kept by
        let time = |line: &str| serde_json::from_str::<Value>(line).ok()?.get("at")?.as_u64();
        let is_kept = |line: &str| time(line).is_some_and(|at| at >= oldest);
        let mut lines = BufReader::new(file).split(b'\n');
        // the lines are in the order of their times: where the first is kept, all are
        let Some(first) = lines.next().transpose()? else { return Ok(()) };
        if is_kept(&String::from_utf8_lossy(&first)) {
            return Ok(());
        }
        let mut kept = String::new();
        for line in lines {
            let line = String::from_utf8_lossy(&line?).into_owned();
            if is_kept(&line) {
                kept.push_str(&line);
                kept.push('\n');
            }
        }
        // a whole new file put in the old one's place: it is never half written
        let next = self.folder.join(format!("{FILE}.next"));
        remove(&next)?;
        private(OpenOptions::new().create_new(true).write(true)).open(&next)?.write_all(kept.as_bytes())?;
        std::fs::rename(&next, self.file())
    }
}

/// a file made so that its person's account alone reads it
fn private(open: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(open, 0o600);
    open
}

fn remove(file: &Path) -> io::Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// seconds since the Unix epoch
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60;

    fn readings(name: &str) -> Readings {
        let folder = std::env::temp_dir().join(format!("delurio-readings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        Readings { folder: folder.join("delurio") }
    }

    fn clause(name: &str) -> Clause<'_> {
        Clause { graph: "shop.pay", kind: "guard", name, digest: "ab12" }
    }

    fn names(r: &Readings) -> Vec<String> {
        let text = std::fs::read_to_string(r.file()).unwrap();
        text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()["name"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn a_reading_holds_what_was_read_and_nothing_more() {
        let r = readings("holds");
        r.keep_at("s-1", &[clause("mayPay")], 1_000 * DAY).unwrap();
        let line: Value = serde_json::from_str(std::fs::read_to_string(r.file()).unwrap().trim()).unwrap();
        let expected = json!({
            "session": "s-1", "graph": "shop.pay", "kind": "guard", "name": "mayPay", "digest": "ab12", "at": 1_000 * DAY,
        });
        assert_eq!(line, expected);
    }

    #[test]
    fn a_reading_is_erased_after_90_days() {
        let r = readings("erased");
        r.keep_at("s", &[clause("first")], 1_000 * DAY).unwrap();
        r.keep_at("s", &[clause("second")], 1_050 * DAY).unwrap();
        r.keep_at("s", &[clause("third")], 1_090 * DAY).unwrap();
        assert_eq!(names(&r), ["first", "second", "third"]);
        r.keep_at("s", &[clause("fourth")], 1_090 * DAY + 1).unwrap();
        assert_eq!(names(&r), ["second", "third", "fourth"]);
        // a run that keeps nothing erases too: every one of these is long past
        r.erase_old().unwrap();
        assert_eq!(names(&r), Vec::<String>::new());
    }

    #[cfg(unix)]
    #[test]
    fn the_record_is_its_person_s_alone() {
        use std::os::unix::fs::PermissionsExt;
        let r = readings("private");
        r.keep_at("s", &[clause("a")], 1_000 * DAY).unwrap();
        r.keep_at("s", &[clause("b")], 1_100 * DAY).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&r.folder), mode(&r.file())), (0o700, 0o600));
    }
}
