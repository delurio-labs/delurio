//! From a piece of work to the steps it is about, as D:recordAct has it: the changed lines of a graph are in a step, or in
//! what steps use; a changed piece of code cites one, or what leads to one; a review is about the steps of the clauses it
//! compared, and a replay about those its scenario walked. Every step found is kept with how it was found. When none is,
//! the graphs `delurio affected` names are, each with its step unknown: a step is never a likely one
//! (D:act-step-never-invented).

mod blocks;
mod pieces;

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use delurio_core::affected::{Change, ChangeStatus, ChangedFile, GraphKind, Hunk, Known, Tree, inside, may_touch};
use delurio_core::cite::at::{Written, parts_at, written};
use delurio_core::cite::graphs::{Graphs, Miss, Named};
use delurio_core::cite::{Cited, Space, argument, clause, mentions};
use delurio_core::nodepath::{basename, dirname, join2};
use delurio_core::schemas::{SchemaKind, is_binding_name, schema_kind_of};
use delurio_core::sources::{self, Overlay, Sources};
use delurio_core::yaml::parsing_once;
use delurio_record::{Clause, How, Kind, Link, NewEvidence, Place, Read, Rests, Touch};
use regex::Regex;

use crate::affected::{DiskTree, git_text, under};
use crate::cite::commit_of;
use blocks::{Block, blocks, innermost};
use pieces::together;

/// One connected piece of a change, and what it leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// `EditsGraph` or `ChangesCode`: a binding follows the graph, and is code
    pub kind: Kind,
    pub place: Place,
    /// the steps it is about; or the graphs alone, each with no step; or nothing, where not even a graph is known
    pub touches: Vec<Touch>,
    /// the clauses that its code cites as it is now
    pub citations: Vec<NewEvidence>,
}

/// The graphs of a worktree, and its files, as they are now.
pub struct Worktree {
    /// absolute
    root: String,
    /// the graphs' folders, from the root
    folders: Vec<String>,
    graphs: Graphs,
    /// what is asked of the disk once: its files, and the commit with the graph files that differ from it
    files: OnceCell<DiskTree>,
    /// the graphs of each folder as `affected` reads them
    known: Vec<OnceCell<Known>>,
    head: OnceCell<Option<(String, HashSet<String>)>>,
}

impl Worktree {
    /// `root` is a worktree's folder and `folders` those of its graphs, both absolute; None where they hold no graph
    /// (`D:recordAct.NO_GRAPHS`).
    pub fn open(root: &str, folders: &[String]) -> Option<Worktree> {
        let graphs = Graphs::under(folders, false);
        let folders: Vec<String> = folders.iter().map(|f| under(root, f)).collect();
        let known = folders.iter().map(|_| OnceCell::new()).collect();
        let (files, head) = (OnceCell::new(), OnceCell::new());
        (!graphs.is_empty()).then(|| Worktree { root: root.to_string(), folders, graphs, files, known, head })
    }

    /// Every piece of these changes, in their order, each with its steps. `before` has the files as they were. What
    /// delurio's own tools write beside a graph (`viz/`, `video/`, the anchors' lock) is no piece.
    pub fn pieces(&self, changed: &[ChangedFile], before: &dyn Tree) -> Vec<Piece> {
        parsing_once(|| changed.iter().flat_map(|file| self.of_file(file, before)).collect())
    }

    /// The clauses whose whole text is in `shown`, as an agent was shown it of `among` (absolute), with or without the
    /// numbers a program puts before each line. Only of a graph's own files: a binding names the steps and has not
    /// their text. A text that stands in several places, of one file or of two, was read only where it was shown as
    /// often: else which of them it was is not known.
    pub fn shown(&self, among: &[String], shown: &str) -> Vec<Read> {
        let shown = Shown::of(shown);
        let texts: Vec<(&String, String)> =
            among.iter().filter_map(|file| Some((file, sources::read_text(file).ok()?))).collect();
        let written_in: Vec<Lines<'_>> = texts.iter().map(|(_, text)| Lines::of(text.lines())).collect();
        let was_shown = |own: &[&str]| {
            let shown = shown.times(own);
            shown > 0 && shown >= written_in.iter().map(|lines| lines.times(own)).sum()
        };
        let mut out: Vec<Read> = Vec::new();
        parsing_once(|| {
            for (file, text) in texts.iter().filter(|(file, _)| self.has_graph_file(file)) {
                let kind = schema_kind_of(file);
                let has_clauses =
                    matches!(kind, Some(SchemaKind::Flow | SchemaKind::Ui | SchemaKind::Needs | SchemaKind::Domain));
                let (Some(kind), true) = (kind, has_clauses) else { continue };
                let lines: Vec<&str> = text.lines().collect();
                let is_there = |w: &Written| {
                    lines
                        .get(w.lines.start() - 1..*w.lines.end())
                        .is_some_and(|own| was_shown(&solid(own.iter().copied())))
                };
                let names: Vec<String> = written(kind, text).into_iter().filter(is_there).map(|w| w.name).collect();
                for named in self.graphs.parts_named(file, text, &names) {
                    // a clause may be written in several places, and was read where all of them were
                    let is_whole = || clause::places(&named).iter().all(|p| was_shown(&solid(p.text.lines())));
                    if named.hit.kind.is_index() || !is_whole() {
                        continue;
                    }
                    let read = Read { clause: clause_of(&named), digest: clause::digest(&named) };
                    if !out.contains(&read) {
                        out.push(read);
                    }
                }
            }
        });
        out
    }

    /// whether a file, by its absolute path, is in one of the graphs' folders
    fn has_graph_file(&self, file: &str) -> bool {
        let own = under(&self.root, file);
        !own.starts_with("..") && self.folders.iter().any(|f| inside(f, &own))
    }

    fn of_file(&self, file: &ChangedFile, before: &dyn Tree) -> Vec<Piece> {
        let kind = match self.place_of(&file.path) {
            Where::Written => return Vec::new(),
            Where::Graph => Kind::EditsGraph,
            Where::Code => Kind::ChangesCode,
        };
        let abs = join2(&self.root, &file.path);
        let now = if file.status == ChangeStatus::Deleted { None } else { sources::read_text(&abs).ok() };
        let then = before.read(file.from.as_deref().unwrap_or(&file.path));
        let texts = Texts { abs: &abs, now: now.as_deref().unwrap_or(""), then: then.as_deref().unwrap_or("") };
        let hunks = file.hunks.as_deref().unwrap_or_default();
        let is_structured = kind == Kind::EditsGraph || is_binding_name(&basename(&file.path));
        let mut found = match () {
            // a file moved or of bytes, or one whose lines are not known
            () if hunks.is_empty() => vec![Found::default()],
            () if is_structured => self.of_parts(kind, &texts, hunks, before),
            () => self.of_code(&texts, hunks),
        };
        let mut out = Vec::new();
        for f in &mut found {
            if !f.touches.iter().any(|t| t.step.is_some()) {
                let only: Vec<Hunk> = f.regions.iter().map(|&i| hunks[i]).collect();
                let of_piece = ChangedFile { hunks: file.hunks.as_ref().map(|_| only), ..file.clone() };
                self.touched_by(&of_piece, before, &mut f.touches);
            }
            let line = |n: Option<usize>| n.and_then(|n| u32::try_from(n).ok());
            let changed = || f.regions.iter().filter_map(|&i| pieces::now(&hunks[i]));
            out.push(Piece {
                kind,
                place: Place {
                    path: file.path.clone(),
                    from_line: line(changed().map(|l| *l.start()).min()),
                    to_line: line(changed().map(|l| *l.end()).max()),
                    name: f.name.take(),
                },
                touches: std::mem::take(&mut f.touches),
                citations: std::mem::take(&mut f.citations),
            });
        }
        out
    }

    fn place_of(&self, path: &str) -> Where {
        let Some(folder) = self.folders.iter().find(|f| inside(f, path)) else { return Where::Code };
        let own = if folder.is_empty() { path } else { path.get(folder.len() + 1..).unwrap_or_default() };
        let name = basename(path);
        if own.split('/').rev().skip(1).any(|s| s == "viz" || s == "video") || name == "anchors.lock.yaml" {
            return Where::Written;
        }
        let is_graph = match schema_kind_of(&join2(&self.root, path)) {
            Some(kind) => kind != SchemaKind::Binding,
            // a kit or a tutorial; and a graph's file that is gone, whose name says enough
            None => name.ends_with(".yaml"),
        };
        if is_graph { Where::Graph } else { Where::Code }
    }

    /// the pieces of a file whose parts have names: a graph's, or a binding's, which names its flow's
    fn of_parts(&self, kind: Kind, texts: &Texts<'_>, hunks: &[Hunk], before: &dyn Tree) -> Vec<Found> {
        let how = if kind == Kind::EditsGraph { How::EditedLines } else { How::Citation };
        let schema = schema_kind_of(texts.abs);
        let at = |text: &str, lines: Option<RangeInclusive<usize>>| -> Vec<String> {
            let (Some(schema), Some(lines)) = (schema, lines) else { return Vec::new() };
            parts_at(schema, text, lines).into_iter().map(|w| w.name).collect()
        };
        // each region's parts: where it stands now, and where what it took away stood
        let mut names: Vec<String> = Vec::new();
        let mut holders = Vec::new();
        for hunk in hunks {
            let mut own = HashSet::new();
            for name in at(texts.now, pieces::now(hunk)).into_iter().chain(at(texts.then, pieces::then(hunk))) {
                let known = names.iter().position(|n| *n == name);
                own.insert(known.unwrap_or_else(|| {
                    names.push(name);
                    names.len() - 1
                }));
            }
            holders.push(own);
        }
        let piece = |regions: Vec<usize>| {
            let mut own: Vec<usize> = regions.iter().flat_map(|&i| holders[i].iter().copied()).collect();
            own.sort_unstable();
            own.dedup();
            let own: Vec<String> = own.into_iter().map(|i| names[i].clone()).collect();
            let touches = self.steps_of_parts(texts, &own, before, how);
            let name = if let [one] = own.as_slice() { one.rsplit('/').next().map(str::to_string) } else { None };
            Found { regions, name, touches, citations: Vec::new() }
        };
        together(&holders).into_iter().map(piece).collect()
    }

    /// the steps that the parts of these names lead to, in the graphs as they are; for one that is gone, as they were
    fn steps_of_parts(&self, texts: &Texts<'_>, names: &[String], before: &dyn Tree, how: How) -> Vec<Touch> {
        let mut touches = Vec::new();
        let mut gone = Vec::new();
        for name in names {
            let found = self.graphs.parts_named(texts.abs, texts.now, std::slice::from_ref(name));
            if found.is_empty() {
                gone.push(name.clone());
            }
            for named in found {
                lead(&mut touches, &named, &self.graphs, how);
            }
        }
        if gone.is_empty() || texts.then.is_empty() {
            return touches;
        }
        // the graph's other files as they were too: a step and what used it often go together
        let mut then = Overlay::on_disk();
        for path in before.files(&under(&self.root, &dirname(texts.abs))) {
            if let Some(text) = before.read(&path) {
                then.put(&join2(&self.root, &path), text);
            }
        }
        then.put(texts.abs, texts.then);
        let then: Arc<dyn Sources> = Arc::new(then);
        sources::reading(then, || {
            let folders: Vec<String> = self.folders.iter().map(|f| join2(&self.root, f)).collect();
            let graphs = Graphs::under(&folders, false);
            for named in graphs.parts_named(texts.abs, texts.then, &gone) {
                lead(&mut touches, &named, &graphs, how);
            }
        });
        touches
    }

    /// the pieces of a file of code, each with the citations of what holds it
    fn of_code(&self, texts: &Texts<'_>, hunks: &[Hunk]) -> Vec<Found> {
        let all = blocks(texts.abs, texts.now);
        let mut holders: Vec<HashSet<usize>> = Vec::new();
        for hunk in hunks {
            let own = match pieces::now(hunk) {
                Some(lines) => lines.filter_map(|l| innermost(&all, l)).collect(),
                // lines taken out of the middle of a block that is still there
                None => {
                    let above = usize::try_from(hunk.new_start).unwrap_or(usize::MAX);
                    let held = innermost(&all, above).filter(|&b| all[b].lines.contains(&above.saturating_add(1)));
                    held.into_iter().collect()
                }
            };
            holders.push(own);
        }
        let cites = Cites::of(texts.now, &all);
        let then: Vec<(usize, Cited)> = cited_in(texts.then);
        let mut out = Vec::new();
        let mut brings_in = Vec::new();
        for regions in together(&holders) {
            let own: HashSet<usize> = regions.iter().flat_map(|&i| holders[i].iter().copied()).collect();
            // an import is there for what uses it, and is a piece only where nothing else changed
            if !own.is_empty() && own.iter().all(|&b| all[b].is_import) {
                brings_in.extend(regions);
                continue;
            }
            let changed: Vec<RangeInclusive<usize>> = regions.iter().filter_map(|&i| pieces::now(&hunks[i])).collect();
            let taken: Vec<RangeInclusive<usize>> = regions.iter().filter_map(|&i| pieces::then(&hunks[i])).collect();
            let mut found = Found { name: only_name(&all, &own), regions, ..Found::default() };
            for cited in cites.held_by(&own, &changed) {
                self.follow(cited, &mut found, true);
            }
            for (line, cited) in &then {
                if taken.iter().any(|l| l.contains(line)) {
                    self.follow(cited, &mut found, false);
                }
            }
            out.push(found);
        }
        if out.is_empty() && !brings_in.is_empty() {
            out.push(Found { regions: brings_in, ..Found::default() });
        }
        out
    }

    /// what a citation in code leads to; and, where the code still has it, that the code rests on it
    fn follow(&self, cited: &Cited, found: &mut Found, is_there: bool) {
        // one that names nothing, or two things, is `check`'s to say
        let Ok(Some(named)) = self.graphs.find_in_text(cited) else { return };
        lead(&mut found.touches, &named, &self.graphs, How::Citation);
        if !is_there || named.hit.kind.is_index() {
            return;
        }
        let clause = clause_of(&named);
        let has = |e: &NewEvidence| matches!(&e.rests, Rests::Clause { clause: c, .. } if *c == clause);
        if !found.citations.iter().any(has) {
            let rests =
                Rests::Clause { clause, clause_digest: clause::digest(&named), graph_commit: self.commit_with(&named) };
            found.citations.push(NewEvidence { rests, link: Link::TookFrom });
        }
    }

    /// the commit that has the clause as it is now
    fn commit_with(&self, named: &Named) -> Option<String> {
        let asked = self.head.get_or_init(|| {
            let head = git_text(&self.root, &["rev-parse", "--verify", "--quiet", "HEAD"])?.trim().to_string();
            let mut args = vec!["status", "--porcelain", "-z", "--no-renames", "--untracked-files=all", "--"];
            args.extend(self.folders.iter().map(|f| if f.is_empty() { "." } else { f.as_str() }));
            let status = git_text(&self.root, &args)?;
            Some((head, status.split('\0').filter_map(|l| l.get(3..)).map(|p| join2(&self.root, p)).collect()))
        });
        let (head, differ) = asked.as_ref()?;
        if named.graph.files().iter().any(|f| differ.contains(f)) {
            return commit_of(named, &self.graphs);
        }
        Some(head.clone())
    }

    /// adds the flows that `delurio affected` names for a change, each with its step unknown
    fn touched_by(&self, file: &ChangedFile, before: &dyn Tree, touches: &mut Vec<Touch>) {
        let files = self.files.get_or_init(|| DiskTree::new(&self.root));
        for (folder, known) in self.folders.iter().zip(&self.known) {
            let mut names = std::iter::once(&file.path).chain(&file.from);
            if known.get().is_none() && !names.any(|path| may_touch(files, folder, path)) {
                continue;
            }
            let known = known.get_or_init(|| Known::of(files, folder));
            // the graphs as they were are read only for a change of theirs
            let base = inside(folder, &file.path).then_some(before);
            let answer = known.affected(&Change::new(folder, files, base, Some(vec![file.clone()])));
            // every graph, as something could not be read, is not a graph that is known
            if answer.all.is_some() {
                continue;
            }
            for graph in answer.graphs.into_iter().filter(|g| g.kind == GraphKind::Flow) {
                add(touches, Touch { flow: graph.id, step: None, how: How::Affected });
            }
        }
    }

    /// The clause a citation names, given as one argument as `delurio cite` takes it: as evidence, and the part itself.
    fn cited(&self, text: &str, link: Link) -> Result<(NewEvidence, Named), Miss> {
        let unknown = |why: &str| Miss::Unknown { why: why.to_string(), nearest: Vec::new() };
        let cited = argument(text).ok_or_else(|| unknown("is no citation (SPEC.md §16)"))?;
        let named = self.graphs.find(&cited)?.ok_or_else(|| unknown("is a pattern, which names no one part"))?;
        if named.hit.kind.is_index() {
            return Err(unknown("is a whole graph or a section of one: name the part itself"));
        }
        let (clause, clause_digest) = (clause_of(&named), clause::digest(&named));
        let rests = Rests::Clause { clause, clause_digest, graph_commit: self.commit_with(&named) };
        Ok((NewEvidence { rests, link }, named))
    }

    /// What an act rests on by this citation, and the steps it leads to, by flow and state.
    ///
    /// # Errors
    /// Why it names no one part (`D:giveEvidence.CLAUSE_UNKNOWN`), or that its graph does not load.
    pub fn evidence(&self, text: &str, link: Link) -> Result<(NewEvidence, Vec<(String, String)>), Miss> {
        parsing_once(|| {
            let (evidence, named) = self.cited(text, link)?;
            let (steps, _) = clause::steps(&named, &self.graphs);
            Ok((evidence, steps.into_iter().map(|s| (s.flow, s.state)).collect()))
        })
    }

    /// The steps of the clauses a review compared, each citation one argument as `delurio cite` takes it, and what the
    /// act then rests on.
    ///
    /// # Errors
    /// The citation that names no one part, and why (`D:giveEvidence.CLAUSE_UNKNOWN`).
    pub fn compared(&self, citations: &[String]) -> Result<(Vec<Touch>, Vec<NewEvidence>), (String, Miss)> {
        parsing_once(|| {
            let (mut touches, mut evidence) = (Vec::new(), Vec::new());
            for text in citations {
                let (new, named) = self.cited(text, Link::ComparedWith).map_err(|miss| (text.clone(), miss))?;
                lead(&mut touches, &named, &self.graphs, How::Comparison);
                evidence.push(new);
            }
            Ok((touches, evidence))
        })
    }
}

/// Lines an agent was shown, to look for others in.
struct Shown<'t> {
    /// as they are, and without the number that `grep -n`, `cat -n` and the agent programs write first: a line of a
    /// graph may begin with a number too
    raw: Lines<'t>,
    bare: Lines<'t>,
}

impl<'t> Shown<'t> {
    fn of(text: &'t str) -> Shown<'t> {
        static NUMBER: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^\s*\d+(?:[:\-\t]|→)").expect("the pattern compiles"));
        let bare = text.lines().map(|l| NUMBER.find(l).map_or(l, |n| &l[n.end()..]));
        Shown { raw: Lines::of(text.lines()), bare: Lines::of(bare) }
    }

    fn times(&self, own: &[&str]) -> usize {
        self.raw.times(own).max(self.bare.times(own))
    }
}

/// a text's lines, but for the empty ones, and where each stands
struct Lines<'t> {
    lines: Vec<&'t str>,
    at: HashMap<&'t str, Vec<usize>>,
}

/// lines as they are compared: without the empty ones, and what is blank at the end of each
fn solid<'l>(lines: impl Iterator<Item = &'l str>) -> Vec<&'l str> {
    lines.map(str::trim_end).filter(|l| !l.is_empty()).collect()
}

impl<'t> Lines<'t> {
    fn of(lines: impl Iterator<Item = &'t str>) -> Lines<'t> {
        let lines = solid(lines);
        let mut at: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, line) in lines.iter().enumerate() {
            at.entry(line).or_default().push(i);
        }
        Lines { lines, at }
    }

    /// how many times these solid lines stand here one after another
    fn times(&self, own: &[&str]) -> usize {
        let starts = own.first().and_then(|first| self.at.get(first));
        starts.map_or(0, |starts| starts.iter().filter(|&&i| self.lines[i..].starts_with(own)).count())
    }
}

/// The steps a scenario walked, by the flow's id and the states it passed, in their order.
pub fn walked<'s>(flow: &str, states: impl IntoIterator<Item = &'s str>) -> Vec<Touch> {
    let mut out = Vec::new();
    for state in states {
        add(&mut out, Touch { flow: flow.to_string(), step: Some(state.to_string()), how: How::Scenario });
    }
    out
}

enum Where {
    /// a graph's own file
    Graph,
    /// written by delurio's tools from a graph
    Written,
    Code,
}

/// a file's text on each side of the change, empty where it is not there
struct Texts<'t> {
    /// absolute
    abs: &'t str,
    now: &'t str,
    then: &'t str,
}

/// a piece as it is found
#[derive(Default)]
struct Found {
    /// its regions of the diff, by their place in it
    regions: Vec<usize>,
    name: Option<String>,
    touches: Vec<Touch>,
    citations: Vec<NewEvidence>,
}

/// adds a touch once; a flow's unknown step gives way to a known one
fn add(touches: &mut Vec<Touch>, touch: Touch) {
    if touch.step.is_some() {
        touches.retain(|t| t.flow != touch.flow || t.step.is_some());
    }
    if !touches.iter().any(|t| t.flow == touch.flow && (t.step == touch.step || touch.step.is_none())) {
        touches.push(touch);
    }
}

/// adds the steps a clause leads to; a flow's part that leads to none still tells the flow
fn lead(touches: &mut Vec<Touch>, named: &Named, graphs: &Graphs, how: How) {
    let (steps, _) = clause::steps(named, graphs);
    // which flow an edit touches without a step is `affected`'s to say
    if steps.is_empty() && named.graph.space == Space::Flow && how != How::EditedLines {
        add(touches, Touch { flow: named.graph.id.clone(), step: None, how });
    }
    for step in steps {
        add(touches, Touch { flow: step.flow, step: Some(step.state), how });
    }
}

pub(crate) fn clause_of(named: &Named) -> Clause {
    let (graph, kind) = (named.graph.id.clone(), named.hit.kind.as_str().to_string());
    Clause { graph, kind, name: named.hit.name.clone() }
}

fn only_name(all: &[Block], own: &HashSet<usize>) -> Option<String> {
    let mut own = own.iter().filter(|&&b| !all[b].is_import);
    let first = own.next()?;
    if own.next().is_some() { None } else { all[*first].name.clone() }
}

/// every citation of a text, with its line
fn cited_in(text: &str) -> Vec<(usize, Cited)> {
    let (mut line, mut seen) = (1, 0);
    let mut out = Vec::new();
    for m in mentions(text) {
        line += text[seen..m.at].matches('\n').count();
        seen = m.at;
        out.extend(m.cited.map(|cited| (line, cited)));
    }
    out
}

/// the citations of a file, each with the block it is written in
struct Cites<'b> {
    all: &'b [Block],
    found: Vec<(usize, Option<usize>, Cited)>,
}

impl<'b> Cites<'b> {
    fn of(text: &str, all: &'b [Block]) -> Cites<'b> {
        let found = cited_in(text).into_iter().map(|(line, cited)| (line, innermost(all, line), cited)).collect();
        Cites { all, found }
    }

    /// The citations that speak of a piece: those on its own lines; those of each block it is in, but not those of a
    /// function inside that block, which are that function's; and what is said above, or in the first line, of every
    /// block around it.
    fn held_by<'c>(
        &'c self,
        own: &'c HashSet<usize>,
        changed: &'c [RangeInclusive<usize>],
    ) -> impl Iterator<Item = &'c Cited> {
        let heads: HashMap<usize, RangeInclusive<usize>> = (0..self.all.len())
            .filter(|&b| own.iter().any(|&o| o != b && self.all[b].lines.contains(&self.all[o].header)))
            .map(|b| (b, *self.all[b].lines.start()..=self.all[b].header))
            .collect();
        self.found.iter().filter_map(move |(line, block, cited)| {
            let is_held = changed.iter().any(|l| l.contains(line))
                || block.is_some_and(|b| own.contains(&b) || heads.get(&b).is_some_and(|h| h.contains(line)));
            is_held.then_some(cited)
        })
    }
}

/// the folders of a project's graphs, absolute: those its file names, else `graphs` at the root
pub fn graph_folders(root: &str) -> Vec<String> {
    let project = delurio_core::config::find(root).and_then(|f| delurio_core::config::read(&f).ok());
    let named = project.map(|p| p.graph_folders()).filter(|f| !f.is_empty());
    let named = named.unwrap_or_else(|| vec![join2(root, "graphs")]);
    named.into_iter().filter(|f| Path::new(f).is_dir()).collect()
}

#[cfg(test)]
mod tests;
