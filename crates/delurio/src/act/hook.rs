//! `delurio act hook`: what an agent program tells as its agent works is kept as acts and as readings, with nothing
//! asked of the agent but the evidence an act lacks (F(act.record) `recording`). It stops nothing: whatever it meets it
//! exits 0, and says why on stderr, which the programs show to the person alone.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};

use delurio_core::affected::{ChangeStatus, ChangedFile, Hunk, Tree, inside};
use delurio_core::config::under;
use delurio_core::nodepath::{basename, dirname, join2, resolve};
use delurio_core::sources;
use delurio_record::{Checkout, Kind, Program, ReadHow, Record, session, written};
use serde_json::json;

use super::event::{CODEX, Edit, Source, Told, What};
use super::patch::{placed, stands};
use super::{Asked, PROGRAMS, Refused, Stop, WHO, asked_of, keep, lacks, print, say, who_is, worktree};
use crate::affected::DiskTree;

/// the largest event that is read: the text of a whole file may be in it, and more than once
const LARGEST: u64 = 64 * 1024 * 1024;

/// How long a session is taken to know how evidence is given, once it was told.
const REMEMBERS_MILLIS: u64 = 60 * 60 * 1000;

pub fn hook(args: &[String]) -> i32 {
    let mut text = String::new();
    let done = std::io::stdin().take(LARGEST).read_to_string(&mut text);
    let done =
        done.map_err(|e| Stop::Cannot(format!("the event cannot be read: {e}"))).and_then(|_| heard(args, &text));
    match done {
        Ok(asks) if asks.is_empty() => {}
        Ok(asks) => {
            let said = asks.join("\n");
            let answer = json!({ "hookEventName": "PostToolUse", "additionalContext": said });
            print(&format!("{}\n", json!({ "hookSpecificOutput": answer })));
        }
        Err(Stop::Usage(why) | Stop::Cannot(why) | Stop::Refused(Refused { said: why, .. })) => {
            say(&format!("delurio act hook: {why}"));
        }
    }
    0
}

/// keeps what the event tells; what is asked of the agent for it
fn heard(args: &[String], text: &str) -> Result<Vec<String>, Stop> {
    let asked = Asked::of(args, &[&WHO[..], &["--command"]].concat(), &[])?;
    asked.words_are(0, "hook takes no words: the event is on stdin")?;
    let told = super::event::read(text).ok_or_else(|| "there is no event on stdin".to_string())?;
    // a session named for this one alone, as a subagent's own, goes before the program's: `delurio cite` has it so too
    let named = asked.value("--session").map(str::to_string).or_else(|| std::env::var("DELURIO_SESSION").ok());
    let named = named.filter(|s| !s.trim().is_empty()).or_else(|| told.session.clone());
    let session = session(named.as_deref()).ok_or_else(|| "the event names no session".to_string())?;
    if told.is_over {
        Record::of_environment().map_err(|e| Stop::Cannot(e.to_string()))?.end_session(&session)?;
        return Ok(Vec::new());
    }
    let asks = changed_by(&asked, &told, &session);
    // after the change: what one command both printed and changed was not read before it changed it
    read_by(&asked, &told, &session);
    asks
}

/// Keeps the clauses the agent was shown. What cannot be kept leaves an act's evidence as not read before, and no more.
fn read_by(asked: &Asked, told: &Told, session: &str) {
    let Some(shown) = &told.shown else { return };
    let files = match &shown.of {
        Source::File(path) => vec![path.clone()],
        Source::Command { command, folder } => files_named(command, folder),
    };
    // each once, whatever links lead to it
    let files: BTreeSet<String> = files.iter().filter(|f| may_have_clauses(f)).map(|f| spelled(f)).collect();
    let files: Vec<String> = files.into_iter().collect();
    // by worktree: what one command showed may be of any of the files it names, in whichever
    let mut roots = BTreeSet::new();
    for (folder, _) in by_folder(files.iter(), |f| f) {
        let root = Checkout::of(Path::new(&folder)).folder;
        if !roots.insert(root.clone()) {
            continue;
        }
        let Ok((_, tree)) = worktree(asked, Path::new(&root)) else { continue };
        let read = tree.shown(&files, &shown.text);
        if read.is_empty() {
            continue;
        }
        let kept = Record::of_environment().and_then(|r| r.readings().keep(session, ReadHow::FileRead, &read));
        if let Err(why) = kept {
            say(&format!("delurio act hook: a reading is not kept: {why}"));
        }
    }
}

/// a path as every other one is spelled
fn spelled(path: &str) -> String {
    resolve(&[&written(Path::new(path))])
}

fn may_have_clauses(file: &str) -> bool {
    file.ends_with(".yaml") && sources::is_file(file)
}

/// The files a shell command names, absolute, as far as its words tell without running it: a path, one with `*` or `?`
/// in its last part, one of a commit (`<rev>:<path>`), each from the folder it ran in or one it went to.
fn files_named(command: &str, folder: &str) -> Vec<String> {
    let words: Vec<&str> =
        command.split(|c: char| c.is_whitespace() || "'\"`;|&<>(){}=,".contains(c)).filter(|w| !w.is_empty()).collect();
    let mut folders = vec![folder.to_string()];
    for pair in words.windows(2) {
        if matches!(pair[0], "cd" | "-C") {
            let to = resolve(&[folder, pair[1]]);
            if !folders.contains(&to) {
                folders.push(to);
            }
        }
    }
    let words: BTreeSet<&str> = words.into_iter().filter(|w| w.contains(".y") || w.contains('*')).collect();
    let mut names: HashMap<String, Vec<String>> = HashMap::new();
    let mut out = BTreeSet::new();
    for word in words {
        let path = word.rsplit_once(':').map_or(word, |(_, path)| path);
        for from in &folders {
            let whole = resolve(&[from, path]);
            if !path.contains(['*', '?']) {
                out.insert(whole);
                continue;
            }
            let (folder, pattern) = (dirname(&whole), basename(&whole));
            if folder.contains(['*', '?']) {
                continue;
            }
            let there = names.entry(folder.clone()).or_insert_with(|| {
                let all = sources::names(&folder).unwrap_or_default();
                all.into_iter().filter(|n| n.ends_with(".yaml")).collect()
            });
            out.extend(there.iter().filter(|n| fits(&pattern, n)).map(|n| join2(&folder, n)));
        }
    }
    out.into_iter().collect()
}

/// Whether a name fits a pattern of `*` and `?`, in a time that no pattern makes long.
fn fits(pattern: &str, name: &str) -> bool {
    let (pattern, name): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut p, mut n) = (0, 0);
    // the last `*`, and how far it was tried
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if pattern.get(p) == Some(&'*') {
            star = Some((p, n));
            p += 1;
        } else if pattern.get(p).is_some_and(|c| *c == '?' || *c == name[n]) {
            (p, n) = (p + 1, n + 1);
        } else if let Some((at, tried)) = star {
            star = Some((at, tried + 1));
            (p, n) = (at + 1, tried + 1);
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// by the folder each file is in, or the nearest above it that is there
fn by_folder<T>(files: impl IntoIterator<Item = T>, path: impl Fn(&T) -> &str) -> BTreeMap<String, Vec<T>> {
    let mut out: BTreeMap<String, Vec<T>> = BTreeMap::new();
    for file in files {
        let mut folder = dirname(path(&file));
        while !Path::new(&folder).is_dir() && dirname(&folder) != folder {
            folder = dirname(&folder);
        }
        out.entry(folder).or_default().push(file);
    }
    out
}

/// Keeps what the agent changed, each file in the worktree it is in, wherever the agent stands.
fn changed_by(asked: &Asked, told: &Told, session: &str) -> Result<Vec<String>, Stop> {
    let edits: Vec<Edit> = told
        .edits
        .iter()
        .filter(|edit| told.agent != CODEX || was_made(edit))
        .map(|edit| Edit {
            path: spelled(&edit.path),
            from: edit.from.as_deref().map(spelled),
            what: edit.what.clone(),
        })
        .collect();
    let mut by_root: BTreeMap<String, (Checkout, Vec<&Edit>)> = BTreeMap::new();
    for (folder, edits) in by_folder(&edits, |e| &e.path) {
        let checkout = Checkout::of(Path::new(&folder));
        by_root.entry(checkout.folder.clone()).or_insert_with(|| (checkout, Vec::new())).1.extend(edits);
    }
    let mut asks = Vec::new();
    for (root, (_, edits)) in by_root {
        let (checkout, tree) = match worktree(asked, Path::new(&root)) {
            Ok(found) => found,
            // most of what an agent edits elsewhere: its own notes, a scratch file
            Err(Stop::Refused(Refused { code: "NO_GRAPHS", .. })) => continue,
            Err(why) => return Err(why),
        };
        let Some(ignored) = ignored(&checkout, &edits) else {
            say("delurio act hook: git does not say which of the files it ignores, so none is kept");
            continue;
        };
        let was = Was::of(&root, &edits, &ignored);
        let pieces = tree.pieces(&was.changed, &was);
        if pieces.is_empty() {
            continue;
        }
        let process = PROGRAMS.iter().find(|(_, name, _)| *name == told.agent).map(|(.., process)| *process);
        let program = process.and_then(|p| Program::above(&[p]));
        let who = who_is(asked, session.to_string(), Some(told.agent), program)?;
        let record = Record::of_environment().map_err(|e| Stop::Cannot(e.to_string()))?;
        let delurio = asked.value("--command").unwrap_or("delurio");
        let kinds = [Kind::EditsGraph, Kind::ChangesCode];
        let known: Vec<Kind> =
            kinds.into_iter().filter(|kind| record.was_told(session, *kind, REMEMBERS_MILLIS)).collect();
        if known.is_empty() {
            // once a while is enough, as whoever reads the record sees by itself that an act was left
            let _ = record.end_abandoned();
        }
        for kept in keep(&record, &who, &checkout, &pieces) {
            let act = kept?;
            // how it is given was said not long ago: every act is asked for once, and the asking stays small
            let ask = if known.contains(&act.kind) {
                lacks(&act).map(|lacks| format!("{} {lacks}", act.id))
            } else {
                asked_of(&act, delurio)
            };
            asks.extend(ask.map(|ask| format!("delurio: act {ask}")));
        }
    }
    Ok(asks)
}

/// The worktree before the edits: their files as they were, and the others as they are.
struct Was<'r> {
    root: &'r str,
    changed: Vec<ChangedFile>,
    before: HashMap<String, Option<String>>,
    now: OnceCell<DiskTree>,
}

impl<'r> Was<'r> {
    fn of(root: &'r str, edits: &[&Edit], ignored: &HashSet<String>) -> Was<'r> {
        let mut was = Was { root, changed: Vec::new(), before: HashMap::new(), now: OnceCell::new() };
        let own = |path: &str| under(root, path);
        for edit in edits {
            let path = own(&edit.path);
            if path.starts_with("..") || path.starts_with(".git/") || ignored.contains(&path) {
                continue;
            }
            let from = edit.from.as_deref().map(own).filter(|f| !f.starts_with(".."));
            let (status, hunks, before) = of_file(edit);
            let status = if from.is_some() { ChangeStatus::Renamed } else { status };
            was.before.insert(from.clone().unwrap_or_else(|| path.clone()), before);
            was.changed.push(ChangedFile { path, from, status, hunks });
        }
        was
    }

    fn now(&self) -> &DiskTree {
        self.now.get_or_init(|| DiskTree::new(self.root))
    }
}

/// what became of a file, where in it, and its text before, as far as they are known
fn of_file(edit: &Edit) -> (ChangeStatus, Option<Vec<Hunk>>, Option<String>) {
    let all = |text: &str| text.lines().count() as u64;
    let now = || sources::read_text(&edit.path).ok();
    match &edit.what {
        What::Made => {
            let hunk = |text: String| Hunk { old_start: 0, old_lines: 0, new_start: 1, new_lines: all(&text) };
            (ChangeStatus::Added, now().map(|text| vec![hunk(text)]), None)
        }
        // what it held is not told, and need not be what the last commit has
        What::Gone => (ChangeStatus::Deleted, None, None),
        What::Pieces(pieces) => match now().and_then(|text| placed(&text, pieces)) {
            Some(found) => (ChangeStatus::Modified, Some(found.hunks), Some(found.before)),
            None => (ChangeStatus::Modified, None, None),
        },
        What::Somewhere => (ChangeStatus::Modified, None, None),
    }
}

/// Whether what a patch says is so in the file. Codex does not say that its hook hears only of a patch that was put on.
fn was_made(edit: &Edit) -> bool {
    let now = || sources::read_text(&edit.path).ok();
    match &edit.what {
        What::Gone => !Path::new(&edit.path).exists(),
        What::Pieces(pieces) => now().is_some_and(|text| stands(&text, pieces)),
        What::Made | What::Somewhere => Path::new(&edit.path).exists(),
    }
}

/// Those of these files that git ignores, relative to the worktree: what a build writes is nobody's work. None where git
/// does not say.
fn ignored(checkout: &Checkout, edits: &[&Edit]) -> Option<HashSet<String>> {
    if checkout.git_common_dir.is_none() {
        return Some(HashSet::new());
    }
    let own = edits.iter().map(|e| under(&checkout.folder, &e.path)).filter(|p| !p.starts_with(".."));
    let asked: String = own.flat_map(|p| [p, "\0".to_string()]).collect();
    let mut git = Command::new("git");
    git.arg("-C").arg(&checkout.folder).args(["check-ignore", "-z", "--stdin"]);
    let mut git = git.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut to = git.stdin.take()?;
    // it answers as it reads, so neither may wait for the other
    let out = std::thread::scope(|scope| {
        scope.spawn(move || to.write_all(asked.as_bytes()));
        git.wait_with_output().ok()
    })?;
    // 1 is that it ignores none
    let is_said = matches!(out.status.code(), Some(0 | 1));
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    is_said.then(|| said.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect())
}

impl Tree for Was<'_> {
    fn files(&self, dir: &str) -> Vec<String> {
        let was = |path: &String| self.before.get(path).is_none_or(Option::is_some);
        let mut out: Vec<String> = self.now().files(dir).into_iter().filter(was).collect();
        let gone = self.before.iter().filter(|(path, text)| text.is_some() && !out.contains(path));
        let gone: Vec<String> = gone.map(|(path, _)| path.clone()).filter(|p| inside(dir, p)).collect();
        out.extend(gone);
        out.sort();
        out
    }

    fn read(&self, path: &str) -> Option<String> {
        self.before.get(path).cloned().unwrap_or_else(|| self.now().read(path))
    }
}
