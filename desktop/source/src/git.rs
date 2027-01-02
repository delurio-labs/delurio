//! What git knows of a folder: its branch, its worktrees, the files changed since a commit, and a file as it was there.
//!
//! The folder may be anyone's, and a repository's own configuration names programs for git to run: a file system
//! monitor, filters, diff drivers, text converters, hooks, a fetch for an object that is not there. So the `git` that is
//! asked here is told, each time, to run none of them (`Repository::command`); it takes no lock and writes nothing.
//! A file that a filter keeps in another form (Git LFS) counts as changed when git cannot tell from its index alone.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, io, thread};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

use crate::{File, Place};

/// Why git did not say.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GitError {
    /// There is no `git` on this computer's path.
    #[error("git is not installed")]
    Missing,
    /// This `git` cannot be kept from running a repository's programs, so it is not asked.
    #[error("git {0} is too old: 2.36 is the oldest that delurio reads with")]
    TooOld(String),
    /// It did not start.
    #[error("git did not start")]
    Start(#[source] io::Error),
    /// It went on for longer than any answer takes, and was ended.
    #[error("git did not answer")]
    NoAnswer,
    /// It ended with an error: its own words.
    #[error("git: {0}")]
    Refused(String),
    /// It said something this does not understand.
    #[error("git's answer to `{0}` is not one delurio knows")]
    Unknown(&'static str),
}

type Result<T> = std::result::Result<T, GitError>;

/// Where a worktree is in its history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    /// On a branch, by its short name.
    Branch(String),
    /// On a commit and no branch.
    Commit(Commit),
}

/// A commit, by its full id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit(String);

impl Commit {
    /// The commit's id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.0
    }

    /// Its first characters, as people write it.
    #[must_use]
    pub fn short(&self) -> &str {
        self.0.get(..7).unwrap_or(&self.0)
    }
}

/// One of a repository's worktrees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    /// Its folder.
    pub path: PathBuf,
    /// Where it is.
    pub head: Head,
    /// Whether its folder is gone.
    pub is_gone: bool,
    /// Whether it is the repository's own, which the others were added to. A bare repository has none.
    pub is_main: bool,
}

/// How a file differs from a commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// It is not in the commit.
    Added,
    /// It has other content, or is another kind of file.
    Modified,
    /// It is in the commit alone.
    Deleted,
    /// A merge left it for the person to settle.
    Conflicted,
}

/// The git repository a folder is in.
#[derive(Clone, Debug)]
pub struct Repository {
    git: PathBuf,
    /// The folder, which every path is relative to.
    folder: PathBuf,
    /// Where git keeps this worktree's own state, `HEAD` and the index among it.
    state: PathBuf,
    /// How long one answer may take.
    patience: Duration,
}

/// How long git may take to answer. The files of a very large folder, read from a slow disk, take most of a minute; a
/// repository whose settings name a file that never ends would have git wait for good.
const PATIENCE: Duration = Duration::from_mins(1);

/// The settings that name a program, and what turns each off. Filters have names of the repository's own, and are
/// turned off one by one.
const OFF: [(&str, &str); 6] = [
    ("core.fsmonitor", "false"),
    ("core.hooksPath", if cfg!(windows) { "NUL" } else { "/dev/null" }),
    ("core.alternateRefsCommand", ""),
    // a folder that only looks like a repository, inside one
    ("safe.bareRepository", "explicit"),
    // else a file that was only touched counts as changed
    ("diff.autoRefreshIndex", "true"),
    ("core.quotePath", "false"),
];

/// The first version with all that is asked here, and with settings given by the environment.
const OLDEST: (u32, u32) = (2, 36);

impl Repository {
    /// The repository the folder is in; none when it is in no repository, which starts no `git`.
    ///
    /// # Errors
    ///
    /// [`GitError`] when there is no `git` to ask, or it refuses: a repository that belongs to somebody else, say.
    pub fn of(place: &Place) -> Result<Option<Self>> {
        if !place.real.ancestors().any(|folder| folder.join(".git").exists()) {
            return Ok(None);
        }
        let git = find(env::var_os("PATH").as_deref(), place).ok_or(GitError::Missing)?;
        let mut this = Self { git, folder: place.path().to_owned(), state: PathBuf::new(), patience: PATIENCE };
        this.check_version()?;
        this.state = PathBuf::from(this.line("rev-parse", &["--absolute-git-dir"])?);
        Ok(Some(this))
    }

    fn check_version(&self) -> Result<()> {
        let said = self.run("version", self.bare_command().arg("version"))?;
        let said = String::from_utf8_lossy(&said);
        let version = said.split_whitespace().nth(2).unwrap_or_default();
        let mut parts = version.split('.').map_while(|part| part.parse().ok());
        let (Some(major), Some(minor)) = (parts.next(), parts.next()) else { return Err(GitError::Unknown("version")) };
        if (major, minor) < OLDEST { Err(GitError::TooOld(version.to_owned())) } else { Ok(()) }
    }

    /// `git` in the folder, with nothing of the caller's environment that would lead it elsewhere.
    fn bare_command(&self) -> Command {
        let mut command = Command::new(&self.git);
        for (name, _) in env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"GIT_") {
                command.env_remove(name);
            }
        }
        command
            .current_dir(&self.folder)
            .stdin(Stdio::null())
            .env("LC_ALL", "C")
            // it writes nothing, the index's own refresh among it
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_LITERAL_PATHSPECS", "1")
            // an object that is not here stays so: a fetch runs what the repository names
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "none");
        set(&mut command, OFF.iter().map(|(key, value)| ((*key).to_owned(), *value)));
        command
    }

    /// The same, with the repository's filters off too. They are looked up each time: a setting may have come since.
    fn command(&self) -> Result<Command> {
        let keys =
            self.run("config", self.bare_command().args(["config", "--includes", "--list", "--name-only", "-z"]))?;
        let mut off: Vec<_> = OFF.iter().map(|(key, value)| ((*key).to_owned(), *value)).collect();
        for key in keys.split(|byte| *byte == 0) {
            let Some(name) = key.strip_prefix(b"filter.").and_then(|key| {
                let end = key.iter().rposition(|byte| *byte == b'.')?;
                Some(&key[..end])
            }) else {
                continue;
            };
            // a name that is no text cannot be given back, so nothing is asked
            let name = str::from_utf8(name).map_err(|_| GitError::Unknown("config"))?;
            let settings = [("clean", ""), ("smudge", ""), ("process", ""), ("required", "false")];
            off.extend(settings.map(|(setting, value)| (format!("filter.{name}.{setting}"), value)));
        }
        let mut command = self.bare_command();
        set(&mut command, off.into_iter());
        Ok(command)
    }

    fn run(&self, what: &'static str, command: &mut Command) -> Result<Vec<u8>> {
        let said = answer(command, self.patience).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound if !self.git.exists() => GitError::Missing,
            _ => GitError::Start(error),
        })?;
        let Some(said) = said else {
            log::warn!("git {what} did not answer in {} s, and was ended", self.patience.as_secs());
            return Err(GitError::NoAnswer);
        };
        if said.status.success() {
            return Ok(said.stdout);
        }
        let why = String::from_utf8_lossy(&said.stderr);
        let why = why.lines().find(|line| !line.trim().is_empty()).unwrap_or(what);
        Err(GitError::Refused(why.trim_start_matches("fatal: ").to_owned()))
    }

    fn ask(&self, what: &'static str, arguments: &[&str]) -> Result<Vec<u8>> {
        self.run(what, self.command()?.arg(what).args(arguments))
    }

    /// An answer of one line.
    fn line(&self, what: &'static str, arguments: &[&str]) -> Result<String> {
        let line = String::from_utf8(self.ask(what, arguments)?).map_err(|_| GitError::Unknown(what))?;
        Ok(line.strip_suffix('\n').unwrap_or(&line).to_owned())
    }

    /// The folder that changes when the branch, a commit or the index does, for [`Watch::add`](crate::Watch::add).
    #[must_use]
    pub fn state_folder(&self) -> &Path {
        &self.state
    }

    /// The branch the folder is on, or its commit. A branch with no commit yet is one too.
    ///
    /// # Errors
    ///
    /// [`GitError`] when git does not say.
    pub fn head(&self) -> Result<Head> {
        match self.line("symbolic-ref", &["--quiet", "HEAD"]) {
            Ok(name) => Ok(Head::Branch(short(&name))),
            // it says nothing of a HEAD that is on no branch
            Err(GitError::Refused(_)) => self.commit("HEAD").map(Head::Commit),
            Err(error) => Err(error),
        }
    }

    /// The commit that a branch, a tag, an id or any other name of git's stands for.
    ///
    /// # Errors
    ///
    /// [`GitError::Refused`] when it stands for none.
    pub fn commit(&self, name: &str) -> Result<Commit> {
        let name = format!("{name}^{{commit}}");
        // what begins with a dash is a name here, and no option
        self.line("rev-parse", &["--verify", "--end-of-options", &name]).map(Commit)
    }

    /// Every worktree of the repository, the main one first. A bare repository's own folder is none.
    ///
    /// # Errors
    ///
    /// [`GitError`] when git does not say.
    pub fn worktrees(&self) -> Result<Vec<Worktree>> {
        worktrees(&self.ask("worktree", &["list", "--porcelain", "-z"])?)
    }

    /// The folder's files that are not as in this commit, or with none as in the last one, by their paths from the
    /// folder. Files that git ignores are left out, and so are submodules, and names that are not Unicode.
    ///
    /// # Errors
    ///
    /// [`GitError`] when git does not say.
    pub fn changed(&self, since: Option<&Commit>) -> Result<BTreeMap<String, Change>> {
        let base = match since {
            Some(commit) => commit.0.clone(),
            None => match self.commit("HEAD") {
                Ok(commit) => commit.0,
                // no commit yet: all there is is new
                Err(GitError::Refused(_)) => self.line("hash-object", &["-t", "tree", "--stdin"])?,
                Err(error) => return Err(error),
            },
        };
        let raw = ["--raw", "-z", "--no-abbrev", "--relative", "--no-renames"];
        let safe = ["--no-ext-diff", "--no-textconv", "--ignore-submodules=all"];
        let said = self.ask("diff", &[&raw[..], &safe, &[&base, "--", "."]].concat())?;
        let mut changed = changes(&said)?;
        let new = self.ask("ls-files", &["-z", "--others", "--exclude-standard", "--", "."])?;
        for path in new.split(|byte| *byte == 0).filter_map(|path| str::from_utf8(path).ok()) {
            // a folder there is a repository of its own
            if !path.is_empty() && !path.ends_with('/') {
                // taken out of the index alone, it is still there
                changed.entry(path.to_owned()).and_modify(|change| *change = Change::Modified).or_insert(Change::Added);
            }
        }
        // `<mode> <id> <stage>\t<path>`, once for each side
        let unmerged = self.ask("ls-files", &["-z", "--unmerged", "--", "."])?;
        for entry in unmerged.split(|byte| *byte == 0).filter_map(|entry| str::from_utf8(entry).ok()) {
            if let Some((_, path)) = entry.split_once('\t') {
                changed.insert(path.to_owned(), Change::Conflicted);
            }
        }
        Ok(changed)
    }

    /// A file of the folder as it was in a commit; none when the commit does not have it. These are the bytes git
    /// keeps, which no filter has turned into the ones on disk.
    ///
    /// # Errors
    ///
    /// [`GitError`] when git does not say.
    pub fn file_at(&self, commit: &Commit, file: &str) -> Result<Option<File>> {
        let listed = self.ask("ls-tree", &["-z", &commit.0, "--", file])?;
        let listed = String::from_utf8_lossy(&listed);
        // `<mode> <type> <id>\t<path>`
        let mut parts = listed.split(['\t', ' ']);
        match (parts.next(), parts.next(), parts.next()) {
            // a link's blob is where it leads
            (Some(mode), Some("blob"), Some(id)) if mode != "120000" => {
                Ok(Some(File::new(self.ask("cat-file", &["blob", id])?, None)))
            }
            _ => Ok(None),
        }
    }

    /// The commits of the folder's history that touched a file: the last one until this moment, and those after it, the
    /// first of them first and no more than so many, each with its time.
    ///
    /// # Errors
    ///
    /// [`GitError`] when git does not say, as of a repository with no commit.
    pub fn commits_of(&self, file: &str, moment: SystemTime, most: usize) -> Result<Commits> {
        let moment = moment.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        // a setting may have each signature checked, which starts a program
        let plain = ["--no-show-signature", "--no-follow", "--format=%H %ct"];
        let ask = |which: &[&str]| -> Result<Vec<(Commit, SystemTime)>> {
            let said = self.ask("log", &[&plain[..], which, &["--", file]].concat())?;
            let commit = |line: &str| {
                let (id, at) = line.split_once(' ')?;
                Some((Commit(id.to_owned()), UNIX_EPOCH + Duration::from_secs(at.parse().ok()?)))
            };
            String::from_utf8_lossy(&said).lines().map(|line| commit(line).ok_or(GitError::Unknown("log"))).collect()
        };
        let before = ask(&["--max-count=1", &format!("--until=@{moment} +0000")])?;
        let mut after = ask(&["--reverse", &format!("--since=@{} +0000", moment + 1)])?;
        after.truncate(most);
        Ok(Commits { before: before.into_iter().next().map(|(commit, _)| commit), after })
    }
}

/// The commits that touched a file, about a moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commits {
    /// The last one until then, when there is one.
    pub before: Option<Commit>,
    /// Those after it with their times, the first of them first.
    pub after: Vec<(Commit, SystemTime)>,
}

/// Runs a program to its end, and gives how it ended and what it said on its two outputs. None when it goes on for longer
/// than this: it is then ended, with what it started.
fn answer(command: &mut Command, patience: Duration) -> io::Result<Option<Output>> {
    let latest = Instant::now() + patience;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // so that what it starts ends with it
        command.process_group(0);
    }
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let (stdout, stderr) = (read(child.stdout.take()), read(child.stderr.take()));
    let left = || latest.saturating_duration_since(Instant::now());
    let said = stdout.recv_timeout(left()).and_then(|stdout| Ok((stdout, stderr.recv_timeout(left())?)));
    if let Ok((stdout, stderr)) = said {
        // it closed both, so it is about to end
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Some(Output { status, stdout: stdout?, stderr: stderr? }));
            }
            if left().is_zero() {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
    end(child);
    Ok(None)
}

/// Reads one of a program's outputs to its end, on a thread of its own.
fn read(output: Option<impl io::Read + Send + 'static>) -> mpsc::Receiver<io::Result<Vec<u8>>> {
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        let mut all = Vec::new();
        let read = output.map_or(Ok(0), |mut output| output.read_to_end(&mut all));
        // nobody waits for one that took too long
        let _ = tell.send(read.map(|_| all));
    });
    told
}

/// Ends a program and what it started.
fn end(mut child: Child) {
    #[cfg(unix)]
    let _ =
        rustix::process::kill_process_group(rustix::process::Pid::from_child(&child), rustix::process::Signal::KILL);
    let _ = child.kill();
    // one that waits for a disk that is gone ends only once that answers
    thread::spawn(move || child.wait());
}

/// Gives git these settings. They come after every file's, and so win.
fn set(command: &mut Command, settings: impl Iterator<Item = (String, &'static str)>) {
    let mut count = 0;
    for (key, value) in settings {
        command.env(format!("GIT_CONFIG_KEY_{count}"), key).env(format!("GIT_CONFIG_VALUE_{count}"), value);
        count += 1;
    }
    command.env("GIT_CONFIG_COUNT", count.to_string());
}

/// The first `git` on the path that is not in the folder: one there would be the folder's own code.
fn find(path: Option<&OsStr>, folder: &Place) -> Option<PathBuf> {
    on_path("git", path).find(|git| {
        let is_outside = |path: &Path| !path.starts_with(&folder.real) && !path.starts_with(folder.path());
        std::fs::canonicalize(git).is_ok_and(|real| is_outside(&real)) && is_outside(git)
    })
}

/// The programs of this name on the path, the first first. A place that hangs on the working directory is left out.
pub(crate) fn on_path(name: &str, path: Option<&OsStr>) -> impl Iterator<Item = PathBuf> {
    let name = format!("{name}{}", env::consts::EXE_SUFFIX);
    let places = path.into_iter().flat_map(env::split_paths).filter(|place| place.is_absolute());
    places.map(move |place| place.join(&name)).filter(|program| is_program(program))
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use rustix::fs::{Access, access};
    path.is_file() && access(path, Access::EXEC_OK).is_ok()
}

#[cfg(not(unix))]
fn is_program(path: &Path) -> bool {
    path.is_file()
}

/// A branch's name as people say it.
fn short(name: &str) -> String {
    name.strip_prefix("refs/heads/").unwrap_or(name).to_owned()
}

/// Reads `git worktree list --porcelain -z`: a line an attribute, and an empty one after each worktree.
fn worktrees(said: &[u8]) -> Result<Vec<Worktree>> {
    let unknown = || GitError::Unknown("worktree");
    let mut all = Vec::new();
    let mut path = None;
    let (mut head, mut is_bare, mut is_gone) = (None, false, false);
    // git lists it before the others, bare or not
    let mut is_main = true;
    for line in said.split(|byte| *byte == 0) {
        if line.is_empty() {
            if let Some(path) = path.take()
                && !is_bare
            {
                all.push(Worktree { path, head: head.take().ok_or_else(unknown)?, is_gone, is_main });
            }
            is_main = false;
            (head, is_bare, is_gone) = (None, false, false);
            continue;
        }
        let (name, value) = line.split_at(line.iter().position(|byte| *byte == b' ').unwrap_or(line.len()));
        let value = value.get(1..).unwrap_or_default();
        let text = || str::from_utf8(value).map_err(|_| unknown());
        match name {
            b"worktree" => path = Some(path_of(value).ok_or_else(unknown)?),
            b"HEAD" => head = Some(Head::Commit(Commit(text()?.to_owned()))),
            b"branch" => head = Some(Head::Branch(short(text()?))),
            b"bare" => is_bare = true,
            b"prunable" => is_gone = true,
            // `detached`, `locked`, and what a later git adds
            _ => {}
        }
    }
    Ok(all)
}

#[cfg(unix)]
#[expect(clippy::unnecessary_wraps, reason = "elsewhere a path is Unicode, and git's bytes may be none")]
fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    Some(OsString::from_vec(bytes.to_vec()).into())
}

#[cfg(not(unix))]
fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    str::from_utf8(bytes).ok().map(OsString::from).map(PathBuf::from)
}

/// Reads `git diff --raw -z`: `:<modes> <ids> <status>`, then the path.
fn changes(said: &[u8]) -> Result<BTreeMap<String, Change>> {
    let mut changed = BTreeMap::new();
    let mut fields = said.split(|byte| *byte == 0).filter(|field| !field.is_empty());
    while let Some(what) = fields.next() {
        let (Some(b':'), Some(path)) = (what.first(), fields.next()) else { return Err(GitError::Unknown("diff")) };
        let change = match what.rsplit(|byte| *byte == b' ').next().and_then(<[u8]>::first) {
            Some(b'A') => Change::Added,
            Some(b'D') => Change::Deleted,
            Some(b'U') => Change::Conflicted,
            Some(b'M' | b'T') => Change::Modified,
            _ => return Err(GitError::Unknown("diff")),
        };
        let Ok(path) = str::from_utf8(path) else { continue };
        changed.insert(path.to_owned(), change);
    }
    Ok(changed)
}

/// Lines that differ between two texts, counted from 0: `old` in the first became `new` in the second. One of them is
/// empty where lines were only added or taken out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// The lines in the first text.
    pub old: Range<usize>,
    /// The lines in the second.
    pub new: Range<usize>,
}

/// How long the search for the smallest difference goes on. Cut short, it gives a larger one, as true.
const SEARCH: Duration = Duration::from_millis(500);

/// The lines that differ between two texts, from the first to the last.
#[must_use]
pub fn diff(old: &str, new: &str) -> Vec<Hunk> {
    let (old, new): (Vec<_>, Vec<_>) = (old.split_inclusive('\n').collect(), new.split_inclusive('\n').collect());
    let ops = capture_diff_slices_deadline(Algorithm::Myers, &old, &new, Some(Instant::now() + SEARCH));
    let differ = ops.iter().filter(|op| !matches!(op, DiffOp::Equal { .. }));
    differ.map(|op| Hunk { old: op.old_range(), new: op.new_range() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_diff_gives_the_lines_that_differ() {
        let hunk = |old, new| Hunk { old, new };
        for (old, new, hunks) in [
            ("a\nb\n", "a\nb\n", vec![]),
            ("a\nb\nc\n", "a\nB\nc\n", vec![hunk(1..2, 1..2)]),
            ("a\nc\n", "a\nb\nc\n", vec![hunk(1..1, 1..2)]),
            ("a\nb\nc\n", "b\nc", vec![hunk(0..1, 0..0), hunk(2..3, 1..2)]),
            ("", "a\n", vec![hunk(0..0, 0..1)]),
        ] {
            assert_eq!(diff(old, new), hunks, "{old:?} to {new:?}");
        }
    }

    #[test]
    fn an_answer_that_is_no_list_is_refused() {
        for said in [&b":100644 100644 a b M"[..], b"M\0flow.yaml\0", b":100644 100644 a b ?\0flow.yaml\0"] {
            assert!(changes(said).is_err(), "{}", said.escape_ascii());
        }
        assert!(worktrees(b"worktree /shop\0\0").is_err());
    }

    /// The repository's settings go on in a pipe that nobody writes to.
    #[test]
    #[cfg(unix)]
    fn a_git_that_never_answers_is_ended() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let git = |arguments: &[&str]| Command::new("git").current_dir(dir.path()).args(arguments).status();
        assert!(git(&["init", "--quiet"])?.success());
        let mut repository = Repository::of(&Place::of(dir.path())?)?.ok_or("it is one")?;
        let pipe = dir.path().join("pipe");
        assert!(Command::new("mkfifo").arg(&pipe).status()?.success());
        fs::write(dir.path().join(".git/config"), format!("[include]\n\tpath = {}\n", pipe.display()))?;

        repository.patience = Duration::from_millis(300);
        let asked = Instant::now();
        assert!(matches!(repository.head(), Err(GitError::NoAnswer)));
        assert!(matches!(repository.changed(None), Err(GitError::NoAnswer)));
        assert!(asked.elapsed() < Duration::from_secs(20));
        Ok(())
    }

    /// What it started holds its output open, and is ended too.
    #[test]
    #[cfg(unix)]
    fn what_a_program_started_ends_with_it() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut shell = Command::new("sh");
        shell.current_dir(dir.path()).args(["-c", "(sleep 2; echo late > late) & echo said"]);
        assert!(answer(&mut shell, Duration::from_millis(200))?.is_none());
        thread::sleep(Duration::from_secs(3));
        assert!(!dir.path().join("late").exists());
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn a_long_answer_on_both_outputs_is_whole() -> io::Result<()> {
        let mut shell = Command::new("sh");
        shell.args(["-c", "head -c 300000 /dev/zero; head -c 300000 /dev/zero >&2; exit 3"]);
        let said = answer(&mut shell, PATIENCE)?.expect("it ends");
        assert_eq!((said.status.code(), said.stdout.len(), said.stderr.len()), (Some(3), 300_000, 300_000));
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn a_git_in_the_folder_is_never_the_one_that_runs() -> io::Result<()> {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let dir = tempfile::tempdir()?;
        let dir = fs::canonicalize(dir.path())?;
        let (shop, tools, links) = (dir.join("shop"), dir.join("tools"), dir.join("links"));
        for folder in [&shop.join("bin"), &tools, &links] {
            fs::create_dir_all(folder)?;
        }
        for git in [shop.join("bin/git"), tools.join("git")] {
            fs::write(&git, "")?;
            fs::set_permissions(git, fs::Permissions::from_mode(0o755))?;
        }
        symlink(shop.join("bin/git"), links.join("git"))?;

        let path = |places: &[&Path]| env::join_paths(places).expect("no colon in a path");
        let place = Place::of(&shop).expect("the folder is there");
        let of = |places: &[&Path]| find(Some(&path(places)), &place);
        assert_eq!(of(&[Path::new("bin"), &shop.join("bin"), &links, &tools]), Some(tools.join("git")));
        assert_eq!(of(&[&shop.join("bin")]), None);
        Ok(())
    }
}
