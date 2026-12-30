//! `delurio act hook`: what an agent program tells as its agent works is kept as acts and as readings, with nothing
//! asked of the agent but the evidence an act lacks (F(act.record) `recording`). It stops nothing: whatever it meets it
//! exits 0, and says why on stderr, which the programs show to the person alone.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;
use std::path::Path;

use delurio_core::affected::{ChangeStatus, ChangedFile, Hunk, Tree, inside};
use delurio_core::nodepath::{basename, dirname, join2, resolve};
use delurio_core::sources;
use delurio_record::{Checkout, Kind, Program, ReadHow, Record, Time, session};
use serde_json::json;

use super::event::{Edit, Source, Told, What};
use super::patch::placed;
use super::{Asked, PROGRAMS, Refused, Stop, WHO, asked_of, keep, lacks, print, who_is, worktree};
use crate::affected::{DiskTree, git_text, under};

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
            eprintln!("delurio act hook: {why}");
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
    for (folder, files) in by_folder(files.into_iter().filter(|f| may_have_clauses(f)), |f| f) {
        let Ok((_, tree)) = worktree(asked, Path::new(&folder)) else { continue };
        let files: Vec<String> = files.into_iter().filter(|f| tree.has_graph_file(f)).collect();
        let read = tree.shown(&files, &shown.text);
        if read.is_empty() {
            continue;
        }
        let kept = Record::of_environment().and_then(|r| r.readings().keep(session, ReadHow::FileRead, &read));
        if let Err(why) = kept {
            eprintln!("delurio act hook: a reading is not kept: {why}");
        }
    }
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
    let mut out: Vec<String> = Vec::new();
    for word in words.iter().filter(|w| w.contains(".y") || w.contains('*')) {
        let path = word.rsplit_once(':').map_or(*word, |(_, path)| path);
        for from in &folders {
            let whole = resolve(&[from, path]);
            let found = if path.contains(['*', '?']) { matching(&whole) } else { vec![whole] };
            out.extend(found.into_iter().filter(|f| !out.contains(f)).collect::<Vec<_>>());
        }
    }
    out
}

/// the files of a folder whose name fits the pattern's last part
fn matching(pattern: &str) -> Vec<String> {
    let (folder, name) = (dirname(pattern), basename(pattern));
    if folder.contains(['*', '?']) {
        return Vec::new();
    }
    let fits = |n: &String| fits(&name.chars().collect::<Vec<_>>(), &n.chars().collect::<Vec<_>>());
    sources::names(&folder).unwrap_or_default().iter().filter(|n| fits(n)).map(|n| join2(&folder, n)).collect()
}

fn fits(pattern: &[char], name: &[char]) -> bool {
    match (pattern, name) {
        ([], []) => true,
        (['*', rest @ ..], _) => fits(rest, name) || (!name.is_empty() && fits(pattern, &name[1..])),
        (['?', p @ ..], [_, n @ ..]) => fits(p, n),
        ([a, p @ ..], [b, n @ ..]) if a == b => fits(p, n),
        _ => false,
    }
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
    let mut by_root: BTreeMap<String, (Checkout, Vec<&Edit>)> = BTreeMap::new();
    for (folder, edits) in by_folder(&told.edits, |e| &e.path) {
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
        let was = Was::of(&root, &edits);
        let pieces = tree.pieces(&was.changed, &was);
        if pieces.is_empty() {
            continue;
        }
        let process = PROGRAMS.iter().find(|(_, name, _)| *name == told.agent).map(|(.., process)| *process);
        let program = process.and_then(|p| Program::above(&[p]));
        let who = who_is(asked, session.to_string(), Some(told.agent), program)?;
        let record = Record::of_environment().map_err(|e| Stop::Cannot(e.to_string()))?;
        let delurio = asked.value("--command").unwrap_or("delurio");
        let since = Time(Time::now().0.saturating_sub(REMEMBERS_MILLIS));
        let kinds = [Kind::EditsGraph, Kind::ChangesCode];
        let known: Vec<Kind> = kinds.into_iter().filter(|kind| record.began_since(session, *kind, since)).collect();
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
    fn of(root: &'r str, edits: &[&Edit]) -> Was<'r> {
        let mut was = Was { root, changed: Vec::new(), before: HashMap::new(), now: OnceCell::new() };
        let own = |path: &str| under(root, path);
        let ignored = ignored(root, &edits.iter().map(|e| own(&e.path)).collect::<Vec<_>>());
        for edit in edits {
            let path = own(&edit.path);
            if path.starts_with("..") || path.starts_with(".git/") || ignored.contains(&path) {
                continue;
            }
            let from = edit.from.as_deref().map(own).filter(|f| !f.starts_with(".."));
            let (status, hunks, before) = was.of_file(edit, &path);
            let status = if from.is_some() { ChangeStatus::Renamed } else { status };
            was.before.insert(from.clone().unwrap_or_else(|| path.clone()), before);
            was.changed.push(ChangedFile { path, from, status, hunks });
        }
        was
    }

    /// what became of a file, where in it, and its text before, as far as they are known
    fn of_file(&self, edit: &Edit, path: &str) -> (ChangeStatus, Option<Vec<Hunk>>, Option<String>) {
        let all = |text: &str| text.lines().count() as u64;
        let now = || sources::read_text(&edit.path).ok();
        match &edit.what {
            What::Made => {
                let hunk = |text: String| Hunk { old_start: 0, old_lines: 0, new_start: 1, new_lines: all(&text) };
                (ChangeStatus::Added, now().map(|text| vec![hunk(text)]), None)
            }
            What::Gone => {
                let was = git_text(self.root, &["show", &format!("HEAD:{path}")]);
                let hunk = |text: &String| Hunk { old_start: 1, old_lines: all(text), new_start: 0, new_lines: 0 };
                (ChangeStatus::Deleted, was.as_ref().map(|text| vec![hunk(text)]), was)
            }
            What::Pieces(pieces) => match now().and_then(|text| placed(&text, pieces)) {
                Some(found) => (ChangeStatus::Modified, Some(found.hunks), Some(found.before)),
                None => (ChangeStatus::Modified, None, None),
            },
            What::Somewhere => (ChangeStatus::Modified, None, None),
        }
    }

    fn now(&self) -> &DiskTree {
        self.now.get_or_init(|| DiskTree::new(self.root))
    }
}

/// those of these files that git ignores: what a build writes is nobody's work
fn ignored(root: &str, paths: &[String]) -> Vec<String> {
    let mut args = vec!["check-ignore", "--"];
    args.extend(paths.iter().map(String::as_str));
    git_text(root, &args).map_or_else(Vec::new, |said| said.lines().map(str::to_string).collect())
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
