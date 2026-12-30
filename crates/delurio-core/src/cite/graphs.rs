//! What a citation names in a project's graphs (SPEC.md §16, Which graph, Which part). The graphs are listed by the
//! `id` their files say, and one is read only when a citation needs it.

use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use regex::Regex;

use super::{Cited, Space, spelled};
use crate::check::{graph_dirs, graph_files, load_place};
use crate::config::shown;
use crate::domain::{DomainPart, in_reading_order, merge_domain};
use crate::error::Error;
use crate::graph;
use crate::js::{self, Object, Value};
use crate::nav::{load_nav, merge_docs};
use crate::nodepath::{dirname, join2, resolve1};
use crate::schemas::{SchemaKind, anchors_in, distance, schema_kind_of};
use crate::sources;
use crate::yaml::read_yaml;

const FORMAT: &str = "delurio-graph/0";

/// what a citation names
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Step,
    Event,
    Guard,
    Assertion,
    Variable,
    Effect,
    Node,
    Need,
    Action,
    Refusal,
    Policy,
    Entity,
    Field,
    Lifecycle,
    Invariant,
    Page,
    Frame,
    Entry,
    Fact,
    Persona,
    Set,
    Goal,
    Flow,
    Section,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Step => "step",
            Kind::Event => "event",
            Kind::Guard => "guard",
            Kind::Assertion => "assertion",
            Kind::Variable => "variable",
            Kind::Effect => "effect",
            Kind::Node => "node",
            Kind::Need => "need",
            Kind::Action => "action",
            Kind::Refusal => "refusal",
            Kind::Policy => "policy",
            Kind::Entity => "entity",
            Kind::Field => "field",
            Kind::Lifecycle => "lifecycle",
            Kind::Invariant => "invariant",
            Kind::Page => "page",
            Kind::Frame => "frame",
            Kind::Entry => "entry",
            Kind::Fact => "fact",
            Kind::Persona => "persona",
            Kind::Set => "set",
            Kind::Goal => "goal",
            Kind::Flow => "flow",
            Kind::Section => "section",
        }
    }

    /// `a guard`, `an event`
    pub fn with_article(self) -> String {
        let word = self.as_str();
        format!("{} {word}", if word.starts_with(['a', 'e', 'i']) { "an" } else { "a" })
    }

    /// a whole flow or a section: given as an index, and no clause
    pub fn is_index(self) -> bool {
        matches!(self, Kind::Flow | Kind::Section)
    }
}

/// a file of a graph
#[derive(Debug, Clone)]
pub struct Part {
    /// absolute
    pub file: String,
    pub text: String,
    /// as it is written
    pub value: Value,
}

/// a graph's files of one kind, read as one
#[derive(Debug, Clone, Default)]
pub struct Doc {
    pub parts: Vec<Part>,
    /// the files' value with its `source` anchors left out
    pub value: Value,
}

/// a graph, read
#[derive(Debug, Clone)]
pub struct Loaded {
    pub space: Space,
    pub id: String,
    /// flow.yaml, the domain's files or the navigation graph's
    pub doc: Doc,
    /// a flow's ui.yaml and needs.yaml
    pub ui: Option<Doc>,
    pub needs: Option<Doc>,
    /// the catalog ui.yaml names: its file and its messages
    pub catalog: Option<(String, Value)>,
}

impl Loaded {
    /// the files it was read from, absolute
    pub fn files(&self) -> Vec<String> {
        let docs = [Some(&self.doc), self.ui.as_ref(), self.needs.as_ref()];
        let parts = docs.into_iter().flatten().flat_map(|d| &d.parts).map(|p| p.file.clone());
        parts.chain(self.catalog.iter().map(|(file, _)| file.clone())).collect()
    }
}

/// a part of a graph that a name finds
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub kind: Kind,
    /// the name, with nothing before it that only tells it apart (`mayDecide`, never `guards/mayDecide`)
    pub name: String,
    /// the keys that lead to each place it is written in, in the value looked in
    pub paths: Vec<Vec<String>>,
    pub value: Value,
}

/// what a citation names: a part, or the whole graph
#[derive(Debug, Clone)]
pub struct Named {
    pub graph: Rc<Loaded>,
    pub hit: Hit,
}

/// why a citation is not given
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miss {
    /// it names nothing: why, and the citations nearest to it
    Unknown { why: String, nearest: Vec<String> },
    /// it names two things: why, and the spelling of each
    Ambiguous { why: String, spellings: Vec<String> },
    /// a graph it needs does not load: a line for each such file
    Unreadable(String),
}

impl Miss {
    /// why, and what to write in its place, to follow the citation in a line
    pub fn said(&self) -> String {
        let either = |list: &[String]| match list.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, others)) => format!("{} or {last}", others.join(", ")),
            None => String::new(),
        };
        match self {
            Miss::Unknown { why, nearest } if nearest.is_empty() => why.clone(),
            Miss::Unknown { why, nearest } => format!("{why}; did you mean {}?", either(nearest)),
            Miss::Ambiguous { why, spellings } if spellings.is_empty() => why.clone(),
            Miss::Ambiguous { why, spellings } => format!("{why}: write {}", either(spellings)),
            Miss::Unreadable(why) => why.clone(),
        }
    }
}

/// a graph of the project, listed
struct Listed {
    id: String,
    /// the folder of a flow or a navigation graph
    dir: String,
    /// a domain's files, in their reading order
    files: Vec<String>,
    loaded: OnceCell<Result<Rc<Loaded>, String>>,
}

/// A project's graphs, as citations look in them.
pub struct Graphs {
    flows: Vec<Listed>,
    domains: Vec<Listed>,
    navs: Vec<Listed>,
    /// a graph is loaded as every command loads it, so one that does not load is said; else only its YAML is read, as
    /// `check` says itself what does not load
    strict: bool,
}

static ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?m)^id:[ \t]+(?:'([^'\r\n]*)'|"([^"\\\r\n]*)"|([^\s'"#]+))[ \t]*(?:#.*)?\r?$"##)
        .expect("the pattern compiles")
});

/// the `id` a graph file says, read from its text, so that a file is parsed only when a citation needs it
fn id_in(text: &str) -> Option<String> {
    if let Some(m) = ID.captures(text) {
        return m.iter().skip(1).flatten().next().map(|x| x.as_str().to_string());
    }
    read_yaml(text).ok()?.get_str("id").map(str::to_string)
}

/// a place as an error line says it
fn line_of(file: &str, line: usize, column: usize, said: &str) -> String {
    format!("{}:{line}:{column}: error: {said} [load]", shown(".", file))
}

fn load_error(dir: &str, file: &str, e: &Error) -> String {
    let (file, at) = load_place(dir, file, e);
    line_of(&file, at.line, at.column, e.first_line())
}

fn part(file: &str) -> Result<Part, String> {
    let text = sources::read_text(file).map_err(|e| line_of(file, 1, 1, &graph::read_error(&e, file)))?;
    let value = read_yaml(&text).map_err(|e| load_error(&dirname(file), file, &e))?;
    if !value.is_object() {
        return Err(line_of(file, 1, 1, "the file is not a map of keys"));
    }
    if let Some(newer) = value.get_str("schema").filter(|s| *s != FORMAT) {
        let said = format!("written in {newer}; this release reads {FORMAT}");
        return Err(line_of(file, 1, 1, &said));
    }
    Ok(Part { file: file.to_string(), text, value })
}

/// a value without its `source` anchors: code that moves changes no rule
fn without_anchors(kind: SchemaKind, mut value: Value) -> Value {
    let mut paths: Vec<Vec<String>> = anchors_in(kind, &value).into_iter().map(|a| a.path).collect();
    if kind == SchemaKind::Needs {
        for (i, need) in value.get_array("needs").into_iter().flatten().enumerate() {
            for j in 0..need.get_array("evidence").map_or(0, Vec::len) {
                let keys = ["needs", &i.to_string(), "evidence", &j.to_string(), "source"];
                paths.push(keys.iter().map(|k| k.to_string()).collect());
            }
        }
    }
    for path in paths {
        let Some((last, above)) = path.split_last() else { continue };
        let holder = above.iter().try_fold(&mut value, |v, key| match v {
            Value::Array(items) => items.get_mut(key.parse::<usize>().ok()?),
            v => v.get_mut(key),
        });
        if let Some(Value::Object(o)) = holder {
            o.remove(last);
        }
    }
    value
}

fn doc(kind: SchemaKind, part: Part) -> Doc {
    Doc { value: without_anchors(kind, part.value.clone()), parts: vec![part] }
}

fn load_flow(listed: &Listed, strict: bool) -> Result<Loaded, String> {
    let dir = &listed.dir;
    let file = join2(dir, "flow.yaml");
    let flow = doc(SchemaKind::Flow, part(&file)?);
    if strict {
        graph::load(dir).map_err(|e| load_error(dir, &file, &e))?;
    }
    let beside = |name: &str, kind: SchemaKind| -> Result<Option<Doc>, String> {
        let file = join2(dir, name);
        if sources::is_file(&file) { part(&file).map(|p| Some(doc(kind, p))) } else { Ok(None) }
    };
    let ui = beside("ui.yaml", SchemaKind::Ui)?;
    let needs = beside("needs.yaml", SchemaKind::Needs)?;
    let catalog = ui.as_ref().and_then(|u| u.value.get_str("catalog")).and_then(|name| {
        let file = join2(dir, name);
        let messages = js::json_parse(&sources::read_text(&file).ok()?).ok()?;
        Some((file, messages))
    });
    Ok(Loaded { space: Space::Flow, id: listed.id.clone(), doc: flow, ui, needs, catalog })
}

fn load_domain(listed: &Listed) -> Result<Loaded, String> {
    let parts = listed.files.iter().map(|f| part(f)).collect::<Result<Vec<_>, _>>()?;
    let texts: Vec<DomainPart> =
        parts.iter().map(|p| DomainPart { file: p.file.clone(), text: p.text.clone() }).collect();
    let value = without_anchors(SchemaKind::Domain, Value::Object(merge_domain(&texts).doc));
    let doc = Doc { parts, value };
    Ok(Loaded { space: Space::Domain, id: listed.id.clone(), doc, ui: None, needs: None, catalog: None })
}

fn load_navigation(listed: &Listed, strict: bool) -> Result<Loaded, String> {
    let dir = &listed.dir;
    let file = join2(dir, "nav.yaml");
    let hand = part(&file)?;
    if strict {
        load_nav(dir, None).map_err(|e| load_error(dir, &file, &e))?;
    }
    let doc = match hand.value.get_str("extends").map(|name| join2(dir, name)) {
        None => doc(SchemaKind::Nav, hand),
        Some(base) => {
            let base = part(&base)?;
            let merged = merge_docs(&base.value, &hand.value).map_err(|e| load_error(dir, &file, &e))?;
            Doc { value: without_anchors(SchemaKind::Nav, Value::Object(merged)), parts: vec![base, hand] }
        }
    };
    Ok(Loaded { space: Space::Nav, id: listed.id.clone(), doc, ui: None, needs: None, catalog: None })
}

/// an id's ends after a dot, the shortest first and the whole id last: `approve`, `review.approve`, ...
fn ends(id: &str) -> Vec<&str> {
    let mut out: Vec<&str> = id.match_indices('.').map(|(i, _)| &id[i + 1..]).rev().collect();
    out.push(id);
    out
}

impl Graphs {
    /// the graphs under `folders`, each once
    pub fn under(folders: &[String], strict: bool) -> Graphs {
        let folders: Vec<String> = folders.iter().map(|f| resolve1(f)).collect();
        let dirs: IndexSet<String> = folders.iter().flat_map(|f| graph_dirs(f)).collect();
        let listed = |dir: &String, name: &str| -> Option<Listed> {
            let id = id_in(&sources::read_text(&join2(dir, name)).ok()?)?;
            Some(Listed { id, dir: dir.clone(), files: Vec::new(), loaded: OnceCell::new() })
        };
        let mut files: IndexSet<String> = IndexSet::new();
        for f in &folders {
            let mut list = Vec::new();
            graph_files(f, &mut list);
            files.extend(list.into_iter().filter(|f| schema_kind_of(f) == Some(SchemaKind::Domain)));
        }
        let mut domains: IndexMap<String, Vec<String>> = IndexMap::new();
        for file in files {
            if let Some(id) = sources::read_text(&file).ok().and_then(|t| id_in(&t)) {
                domains.entry(id).or_default().push(file);
            }
        }
        Graphs {
            flows: dirs.iter().filter_map(|d| listed(d, "flow.yaml")).collect(),
            navs: dirs.iter().filter_map(|d| listed(d, "nav.yaml")).collect(),
            domains: domains
                .into_iter()
                .map(|(id, files)| {
                    let files = in_reading_order(&files);
                    Listed { id, dir: String::new(), files, loaded: OnceCell::new() }
                })
                .collect(),
            strict,
        }
    }

    fn of(&self, space: Space) -> &[Listed] {
        match space {
            Space::Flow => &self.flows,
            Space::Domain => &self.domains,
            Space::Nav => &self.navs,
        }
    }

    /// whether the project has no graph at all
    pub fn is_empty(&self) -> bool {
        self.flows.is_empty() && self.domains.is_empty() && self.navs.is_empty()
    }

    fn load(&self, listed: &Listed) -> Result<Rc<Loaded>, String> {
        let read = || {
            Ok(Rc::new(match () {
                () if !listed.files.is_empty() => load_domain(listed)?,
                () if self.flows.iter().any(|f| std::ptr::eq(f, listed)) => load_flow(listed, self.strict)?,
                () => load_navigation(listed, self.strict)?,
            }))
        };
        listed.loaded.get_or_init(read).clone()
    }

    /// the id of the flow whose folder this is
    pub(super) fn flow_in(&self, dir: &str) -> Option<&str> {
        self.flows.iter().find(|f| f.dir == dir).map(|f| f.id.as_str())
    }

    /// the nodes of a flow's screens that say one of these messages of its catalog
    pub(super) fn nodes_saying(&self, flow: &str, keys: &[String]) -> Vec<String> {
        let Some(g) = self.flows.iter().find(|f| f.id == flow).and_then(|f| self.load(f).ok()) else {
            return Vec::new();
        };
        let nodes = g.ui.as_ref().and_then(|ui| ui.value.get_object("nodes")).into_iter().flat_map(Object::iter);
        let says = |node: &Value| message_keys(node).any(|k| keys.iter().any(|key| key == k));
        nodes.filter(|(_, node)| says(node)).map(|(name, _)| name.clone()).collect()
    }

    /// The id and the flow.yaml of every flow whose text has `word` in it, read as YAML alone, and a line for each that
    /// cannot be read: a flow that never writes an action's name does not invoke it, and reading it takes most of the
    /// time of an answer.
    pub(super) fn flows_with(&self, word: &str) -> (Vec<(&str, Value)>, Vec<String>) {
        let (mut read, mut not) = (Vec::new(), Vec::new());
        for listed in &self.flows {
            let file = join2(&listed.dir, "flow.yaml");
            // a name written with an escape in it is not found by its letters
            if sources::read_text(&file).is_ok_and(|text| !text.contains(word) && !text.contains('\\')) {
                continue;
            }
            match part(&file) {
                Ok(p) => read.push((listed.id.as_str(), p.value)),
                Err(why) => not.push(why),
            }
        }
        (read, not)
    }

    /// the same part, of the same kind and name, as its graph's files read now: through other sources, as they were in
    /// a commit; None where it is not there
    pub fn reread(&self, named: &Named) -> Option<Hit> {
        let (g, hit) = (&named.graph, &named.hit);
        let listed = self.of(g.space).iter().find(|l| l.id == g.id)?;
        let again = match g.space {
            Space::Flow => load_flow(listed, false),
            Space::Domain => load_domain(listed),
            Space::Nav => load_navigation(listed, false),
        }
        .ok()?;
        part_of(&again, hit.kind.as_str(), &hit.name)
    }

    /// The part that a clause kept earlier names, by its graph's whole id, its kind (`Kind::as_str`) and its name;
    /// `Ok(None)` where it is not there any more.
    ///
    /// # Errors
    /// A line for its graph, where that does not load: whether the part is there is then not known.
    pub fn clause(&self, graph: &str, kind: &str, name: &str) -> Result<Option<Named>, String> {
        let mut unread = None;
        for listed in [&self.flows, &self.domains, &self.navs].into_iter().flatten().filter(|l| l.id == graph) {
            match self.load(listed) {
                Ok(graph) => {
                    if let Some(hit) = part_of(&graph, kind, name) {
                        return Ok(Some(Named { graph, hit }));
                    }
                }
                Err(why) => unread = Some(why),
            }
        }
        unread.map_or(Ok(None), Err)
    }

    /// the graphs `name` names: the one whose id it is, or else each whose id ends with it after a dot
    fn named(&self, space: Space, name: &str) -> Vec<&Listed> {
        let all = self.of(space);
        let whole: Vec<&Listed> = all.iter().filter(|l| l.id == name).collect();
        if !whole.is_empty() {
            return whole;
        }
        all.iter().filter(|l| l.id.strip_suffix(name).is_some_and(|before| before.ends_with('.'))).collect()
    }

    /// the shortest way to name the graph `id` that names no other
    pub fn short(&self, space: Space, id: &str) -> String {
        ends(id)
            .into_iter()
            .find(|end| matches!(self.named(space, end).as_slice(), [one] if one.id == id))
            .unwrap_or(id)
            .to_string()
    }

    fn graph(&self, space: Space, name: &str, cited: &Cited) -> Result<&Listed, Miss> {
        let found = self.named(space, name);
        match found.as_slice() {
            [one] => Ok(one),
            [] => {
                let what = match space {
                    Space::Flow => "flow",
                    Space::Domain => "domain",
                    Space::Nav => "navigation graph",
                };
                let ids: Vec<&str> = self.of(space).iter().map(|l| l.id.as_str()).collect();
                let near = nearest(name, ids.iter().map(|id| id.to_string()), |query, id| {
                    ends(id).into_iter().filter_map(|end| closeness(query, end)).min()
                });
                // each by the end of its id that is nearest to what was written, where that names it alone
                let written = |id: &String| {
                    let end = ends(id).into_iter().filter_map(|end| Some((closeness(name, end)?, end))).min();
                    let alone =
                        end.filter(|(_, end)| self.named(space, end).len() == 1).map(|(_, end)| end.to_string());
                    spelled(space, Some(&alone.unwrap_or_else(|| self.short(space, id))), cited.name.as_deref())
                };
                let nearest = near.iter().map(written).collect();
                Err(Miss::Unknown { why: format!("names no {what} of the project"), nearest })
            }
            several => {
                let ids: IndexSet<&str> = several.iter().map(|l| l.id.as_str()).collect();
                if ids.len() == 1 {
                    let files: Vec<String> = several.iter().map(|l| shown(".", &l.dir)).collect();
                    let why = format!("names two graphs with one id, in {}: give each its own", files.join(" and "));
                    return Err(Miss::Ambiguous { why, spellings: Vec::new() });
                }
                let spellings =
                    ids.iter().map(|id| spelled(space, Some(&self.short(space, id)), cited.name.as_deref())).collect();
                Err(Miss::Ambiguous { why: format!("names {} graphs", several.len()), spellings })
            }
        }
    }

    /// What a citation names, or why it is not given. `Ok(None)` is a pattern (`FAIL.*`): its flow is there, and the
    /// name is the reader's.
    pub fn find(&self, cited: &Cited) -> Result<Option<Named>, Miss> {
        match cited.space {
            Space::Flow => self.find_in_flow(cited),
            space => self.find_elsewhere(space, cited),
        }
    }

    /// As `find`, for a citation read in a text, where a `/` may be the writer's own: `D:accept/D:reject` cites the
    /// action `accept`, as no graph is called so.
    pub fn find_in_text(&self, cited: &Cited) -> Result<Option<Named>, Miss> {
        let first = self.find(cited);
        if cited.space == Space::Flow || !matches!(first, Err(Miss::Unknown { .. })) {
            return first;
        }
        if let Some(graph) = cited.graph.as_ref().filter(|g| self.named(cited.space, g).is_empty()) {
            let shorter = Cited { graph: None, name: Some(graph.clone()), ..cited.clone() };
            return self.find(&shorter).or(first);
        }
        first
    }

    fn find_in_flow(&self, cited: &Cited) -> Result<Option<Named>, Miss> {
        let listed = self.graph(Space::Flow, cited.graph.as_deref().unwrap_or_default(), cited)?;
        let pattern = cited.name.as_ref().is_some_and(|n| n.contains('*'));
        if pattern {
            return Ok(None);
        }
        let graph = self.load(listed).map_err(Miss::Unreadable)?;
        let Some(name) = &cited.name else {
            let hit = whole(&graph);
            return Ok(Some(Named { graph, hit }));
        };
        let short = cited.graph.as_deref();
        let mut found = flow_parts(&graph, name);
        if found.len() > 1 {
            let spellings =
                found.iter().map(|(s, _)| spelled(Space::Flow, short, Some(&format!("{s}/{name}")))).collect();
            let kinds: Vec<String> = found.iter().map(|(_, h)| h.kind.with_article()).collect();
            return Err(Miss::Ambiguous { why: format!("is {} of {}", kinds.join(" and "), graph.id), spellings });
        }
        match found.pop() {
            Some((_, hit)) => Ok(Some(Named { graph, hit })),
            None => {
                let near = nearest(name, flow_names(&graph).into_iter(), closeness);
                let nearest = near.iter().map(|n| spelled(Space::Flow, short, Some(n))).collect();
                Err(Miss::Unknown { why: format!("names nothing in {}", graph.id), nearest })
            }
        }
    }

    fn find_elsewhere(&self, space: Space, cited: &Cited) -> Result<Option<Named>, Miss> {
        let name = cited.name.as_deref().unwrap_or_default();
        let look: Vec<&Listed> = match &cited.graph {
            Some(graph) => vec![self.graph(space, graph, cited)?],
            None => self.of(space).iter().collect(),
        };
        let mut graphs = Vec::new();
        for listed in look {
            graphs.push(self.load(listed).map_err(Miss::Unreadable)?);
        }
        let parts = |v: &Value| if space == Space::Domain { domain_parts(v, name) } else { nav_parts(v, name) };
        let found: Vec<(Rc<Loaded>, Vec<Hit>)> =
            graphs.iter().map(|g| (g.clone(), parts(&g.doc.value))).filter(|(_, h)| !h.is_empty()).collect();
        if let [(graph, hits)] = found.as_slice() {
            if let [hit] = hits.as_slice() {
                return Ok(Some(Named { graph: graph.clone(), hit: hit.clone() }));
            }
            let kinds: Vec<String> = hits.iter().map(|h| h.kind.with_article()).collect();
            let why = format!("is {} of {}: rename one of them", kinds.join(" and "), graph.id);
            return Err(Miss::Ambiguous { why, spellings: Vec::new() });
        }
        if !found.is_empty() {
            let spellings =
                found.iter().map(|(g, _)| spelled(space, Some(&self.short(space, &g.id)), Some(name))).collect();
            let ids: Vec<&str> = found.iter().map(|(g, _)| g.id.as_str()).collect();
            return Err(Miss::Ambiguous { why: format!("is a name of {}", ids.join(" and of ")), spellings });
        }
        let mut names: IndexMap<String, usize> = IndexMap::new();
        for g in &graphs {
            for n in other_names(space, &g.doc.value) {
                *names.entry(n).or_default() += 1;
            }
        }
        let near = nearest(name, names.keys().cloned(), closeness);
        // a name that two graphs have is written with its graph
        let mut nearest: Vec<String> = Vec::new();
        for n in &near {
            if names.get(n) == Some(&1) && cited.graph.is_none() {
                nearest.push(spelled(space, None, Some(n)));
                continue;
            }
            for g in graphs.iter().filter(|g| other_names(space, &g.doc.value).contains(n)) {
                nearest.push(spelled(space, Some(&self.short(space, &g.id)), Some(n)));
            }
        }
        nearest.truncate(NEAREST);
        let what = if space == Space::Domain { "domain" } else { "navigation graph" };
        let why = match graphs.as_slice() {
            [] => format!("names nothing: the project has no {what}"),
            [one] => format!("names nothing in {}", one.id),
            _ => format!("names nothing in any {what} of the project"),
        };
        Err(Miss::Unknown { why, nearest })
    }
}

/// the part of a graph of this kind and name
fn part_of(g: &Loaded, kind: &str, name: &str) -> Option<Hit> {
    let found = match g.space {
        Space::Flow if kind == Kind::Flow.as_str() => vec![whole(g)],
        Space::Flow if kind == Kind::Section.as_str() => {
            g.doc.parts.iter().filter_map(|p| section(&p.value, name)).collect()
        }
        Space::Flow => FLOW_KEYS.iter().filter_map(|key| under(g, key, name)).collect(),
        Space::Domain => domain_parts(&g.doc.value, name),
        Space::Nav => nav_parts(&g.doc.value, name),
    };
    found.into_iter().find(|h| h.kind.as_str() == kind)
}

/// the most names given as nearest
const NEAREST: usize = 3;

/// how near a name is to the one asked for, the nearest first; None where they have nothing to do with each other
fn closeness(query: &str, name: &str) -> Option<usize> {
    let (q, n) = (query.to_lowercase(), name.to_lowercase());
    let last = |s: &str| s.rsplit('/').next().unwrap_or_default().to_string();
    // the name itself, written under the key it is told apart by, or as a variable's value
    if last(&q) == last(&n) {
        return Some(0);
    }
    let far = distance(&q, &n);
    let slips = if js::len16(&q) < 5 { 1 } else { 2.max(js::len16(&q) / 4) };
    if far <= slips {
        return Some(far);
    }
    // a longer name that holds the one asked for, or one that is most of it
    let holds = q.len() >= 4 && n.contains(&q) || 2 * n.len() > q.len() && n.len() >= 4 && q.contains(&n);
    holds.then_some(100 + n.len().abs_diff(q.len()))
}

fn nearest(
    query: &str,
    names: impl Iterator<Item = String>,
    close: impl Fn(&str, &str) -> Option<usize>,
) -> Vec<String> {
    let mut near: Vec<(usize, String)> = names.filter_map(|n| Some((close(query, &n)?, n))).collect();
    near.sort_by_key(|(c, _)| *c);
    near.into_iter().map(|(_, n)| n).take(NEAREST).collect()
}

/// `vec!["a".to_string(), ..]`
fn keys(path: &[&str]) -> Vec<String> {
    path.iter().map(|k| k.to_string()).collect()
}

/// the entry of the map at `section` named `name`
fn in_map(v: &Value, section: &str, name: &str, kind: Kind) -> Option<Hit> {
    let value = v.get_object(section)?.get(name)?.clone();
    Some(Hit { kind, name: name.to_string(), paths: vec![keys(&[section, name])], value })
}

/// the items of the list at `section` whose `id` is `name`, as one
fn in_list(v: &Value, section: &str, name: &str, kind: Kind) -> Option<Hit> {
    let i = v.get_array(section)?.iter().position(|x| x.get_str("id") == Some(name))?;
    let value = v.get_array(section)?.get(i)?.clone();
    Some(Hit { kind, name: name.to_string(), paths: vec![keys(&[section, &i.to_string()])], value })
}

fn section(v: &Value, name: &str) -> Option<Hit> {
    let value = v.get(name)?.clone();
    Some(Hit { kind: Kind::Section, name: name.to_string(), paths: vec![keys(&[name])], value })
}

/// the keys a flow's parts are written under, in the order a bare name is looked for (SPEC.md §16, Which part)
pub(super) const FLOW_KEYS: [&str; 8] =
    ["states", "events", "guards", "assertions", "context", "effects", "nodes", "needs"];
/// the first of them, a name in two of which is ambiguous
const FIRST: usize = 4;

/// the part of a flow written under `key` and named `name`: `<state>/<EVENT>` and `<variable>/<value>` too
pub(super) fn under(g: &Loaded, key: &str, name: &str) -> Option<Hit> {
    let flow = &g.doc.value;
    match key {
        "states" => in_map(flow, "states", name, Kind::Step).or_else(|| {
            let (state, event) = name.split_once('/')?;
            let value = flow.get_object("states")?.get(state)?.get_object("on")?.get(event)?.clone();
            let paths = vec![keys(&["states", state, "on", event])];
            Some(Hit { kind: Kind::Event, name: name.to_string(), paths, value })
        }),
        "events" => {
            let mut by_state = Object::new();
            let mut paths = Vec::new();
            for (state, st) in flow.get_object("states")?.iter() {
                if let Some(spec) = st.get_object("on").and_then(|on| on.get(name)) {
                    by_state.insert(state.clone(), spec.clone());
                    paths.push(keys(&["states", state, "on", name]));
                }
            }
            let value = Value::Object(by_state);
            (!paths.is_empty()).then(|| Hit { kind: Kind::Event, name: name.to_string(), paths, value })
        }
        "guards" => in_map(flow, "guards", name, Kind::Guard),
        "assertions" => in_list(flow, "assertions", name, Kind::Assertion),
        "context" => in_map(flow, "context", name, Kind::Variable).or_else(|| {
            let (variable, wanted) = name.split_once('/')?;
            let var = flow.get_object("context")?.get(variable)?;
            let i = var.get_array("values")?.iter().position(|v| js::to_js_string(v) == wanted)?;
            let mut value = Object::new();
            value.insert("value", var.get_array("values")?.get(i)?.clone());
            let mut paths = vec![keys(&["context", variable, "values", &i.to_string()])];
            if let Some(say) = var.get_object("say").and_then(|s| s.get(wanted)) {
                value.insert("say", say.clone());
                paths.push(keys(&["context", variable, "say", wanted]));
            }
            Some(Hit { kind: Kind::Variable, name: name.to_string(), paths, value: Value::Object(value) })
        }),
        "effects" => in_map(flow, "effects", name, Kind::Effect),
        "nodes" => {
            let mut hit = in_map(&g.ui.as_ref()?.value, "nodes", name, Kind::Node)?;
            let messages = messages(g, &hit.value);
            if let Value::Object(node) = &mut hit.value
                && !messages.is_empty()
            {
                node.insert("messages", Value::Object(messages));
            }
            Some(hit)
        }
        "needs" => in_list(&g.needs.as_ref()?.value, "needs", name, Kind::Need),
        _ => None,
    }
}

/// the messages that a node's keys have in the catalog `ui.yaml` names
pub(super) fn messages(g: &Loaded, node: &Value) -> Object {
    let mut out = Object::new();
    let Some((_, catalog)) = &g.catalog else { return out };
    for key in message_keys(node) {
        if let Some(message) = catalog.get(key) {
            out.insert(key, message.clone());
        }
    }
    out
}

/// the keys of the messages a node says
fn message_keys(node: &Value) -> impl Iterator<Item = &str> {
    ["name", "text", "value"].into_iter().filter_map(|name| node.get(name)).flat_map(|words| {
        let one_of = words.get_array("oneOf").into_iter().flatten().filter_map(Value::as_str);
        words.get_str("key").into_iter().chain(one_of)
    })
}

/// a whole flow, its screens and its needs with it
fn whole(g: &Loaded) -> Hit {
    let mut value = Object::new();
    for (key, doc) in [("flow", Some(&g.doc)), ("ui", g.ui.as_ref()), ("needs", g.needs.as_ref())] {
        if let Some(doc) = doc {
            value.insert(key, doc.value.clone());
        }
    }
    Hit { kind: Kind::Flow, name: g.id.clone(), paths: vec![Vec::new()], value: Value::Object(value) }
}

/// what `name` names in a flow, each with the key it is written under: one, or as many as the name is ambiguous
fn flow_parts(g: &Loaded, name: &str) -> Vec<(&'static str, Hit)> {
    if let Some((key, rest)) = name.split_once('/')
        && let Some(key) = FLOW_KEYS.into_iter().find(|k| *k == key)
        && let Some(hit) = under(g, key, rest)
    {
        return vec![(key, hit)];
    }
    let of = |key: &'static str| under(g, key, name).map(|hit| (key, hit));
    let first: Vec<_> = FLOW_KEYS[..FIRST].iter().filter_map(|k| of(k)).collect();
    if !first.is_empty() {
        return first;
    }
    let next = FLOW_KEYS[FIRST..].iter().find_map(|k| of(k));
    // a top-level key is there as it is written, a `source` too
    let raw = || g.doc.parts.iter().find_map(|p| section(&p.value, name)).map(|hit| ("", hit));
    next.or_else(raw).into_iter().collect()
}

/// the names of a flow's parts under one of its keys
pub(super) fn names_under(g: &Loaded, key: &str) -> Vec<String> {
    let of = |v: Option<&Value>| -> Vec<String> {
        match v {
            Some(Value::Object(o)) => o.keys().cloned().collect(),
            Some(Value::Array(items)) => items.iter().filter_map(|x| x.get_str("id")).map(str::to_string).collect(),
            _ => Vec::new(),
        }
    };
    let flow = &g.doc.value;
    match key {
        "events" => {
            let states = flow.get_object("states").into_iter().flat_map(Object::values);
            let events: IndexSet<String> =
                states.filter_map(|s| s.get_object("on")).flat_map(|on| on.keys().cloned()).collect();
            events.into_iter().collect()
        }
        "nodes" => of(g.ui.as_ref().and_then(|u| u.value.get("nodes"))),
        "needs" => of(g.needs.as_ref().and_then(|n| n.value.get("needs"))),
        key => of(flow.get(key)),
    }
}

/// every name a citation of the flow may give, spelled so that it names one part
fn flow_names(g: &Loaded) -> Vec<String> {
    let mut out: IndexSet<String> = IndexSet::new();
    for key in FLOW_KEYS {
        for name in names_under(g, key) {
            let found = flow_parts(g, &name);
            let bare = matches!(found.as_slice(), [(k, _)] if *k == key);
            out.insert(if bare { name } else { format!("{key}/{name}") });
        }
    }
    for (variable, var) in g.doc.value.get_object("context").into_iter().flat_map(Object::iter) {
        for value in var.get_array("values").into_iter().flatten() {
            out.insert(format!("{variable}/{}", js::to_js_string(value)));
        }
    }
    out.extend(g.doc.value.as_object().into_iter().flat_map(|o| o.keys().cloned()));
    out.into_iter().collect()
}

/// what `name` names in a domain, or in one of its files
pub(super) fn domain_parts(v: &Value, name: &str) -> Vec<Hit> {
    let Some((owner, member)) = name.split_once('.') else {
        return [
            in_map(v, "actions", name, Kind::Action),
            in_map(v, "entities", name, Kind::Entity),
            in_list(v, "invariants", name, Kind::Invariant),
            section(v, name),
        ]
        .into_iter()
        .flatten()
        .collect();
    };
    let inside = |section: &str, within: &str, kind: Kind| -> Option<Hit> {
        let value = v.get_object(section)?.get(owner)?.get_object(within)?.get(member)?.clone();
        Some(Hit { kind, name: name.to_string(), paths: vec![keys(&[section, owner, within, member])], value })
    };
    let lifecycle = || -> Option<Hit> {
        let value = v.get_object("entities")?.get(owner)?.get("lifecycle")?.clone();
        let paths = vec![keys(&["entities", owner, "lifecycle"])];
        Some(Hit { kind: Kind::Lifecycle, name: name.to_string(), paths, value })
    };
    let policy = || -> Option<Hit> {
        let lists = |p: &Value| p.get_array("do").is_some_and(|d| d.iter().any(|a| a.as_str() == Some(owner)));
        let found: Vec<(usize, &Value)> =
            v.get_array("policies")?.iter().enumerate().filter(|(_, p)| lists(p)).collect();
        let paths = found.iter().map(|(i, _)| keys(&["policies", &i.to_string()])).collect();
        let value = Value::Array(found.iter().map(|(_, p)| (*p).clone()).collect());
        (!found.is_empty()).then(|| Hit { kind: Kind::Policy, name: name.to_string(), paths, value })
    };
    [
        inside("actions", "refusals", Kind::Refusal),
        if member == "policy" { policy() } else { None },
        inside("entities", "fields", Kind::Field),
        if member == "lifecycle" { lifecycle() } else { None },
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// the maps of a navigation graph whose keys a bare name cites, each with its kind
pub(super) const NAV_KEYS: [(&str, Kind); 5] = [
    ("pages", Kind::Page),
    ("guards", Kind::Guard),
    ("facts", Kind::Fact),
    ("personas", Kind::Persona),
    ("sets", Kind::Set),
];

/// the ends an entry goes from: one, or each of a list
fn froms(entry: &Value) -> Vec<&str> {
    graph::strings(entry.get("from")).into_iter().chain(entry.get_str("from")).collect()
}

/// what `name` names in a navigation graph, or in one of its files
pub(super) fn nav_parts(v: &Value, name: &str) -> Vec<Hit> {
    if let Some((from, to)) = name.split_once("->") {
        let goes = |e: &Value| e.get_str("to") == Some(to) && froms(e).contains(&from);
        let found: Vec<(usize, &Value)> =
            v.get_array("entries").into_iter().flatten().enumerate().filter(|(_, e)| goes(e)).collect();
        if found.is_empty() {
            return Vec::new();
        }
        let paths = found.iter().map(|(i, _)| keys(&["entries", &i.to_string()])).collect();
        let value = Value::Array(found.iter().map(|(_, e)| (*e).clone()).collect());
        return vec![Hit { kind: Kind::Entry, name: name.to_string(), paths, value }];
    }
    if let Some(frame) = name.strip_prefix("frame:") {
        let hit = in_map(v, "frames", frame, Kind::Frame);
        return hit.map(|h| Hit { name: name.to_string(), ..h }).into_iter().collect();
    }
    let mut out: Vec<Hit> = NAV_KEYS.iter().filter_map(|(key, kind)| in_map(v, key, name, *kind)).collect();
    out.extend(in_list(v, "goals", name, Kind::Goal));
    out.extend(section(v, name));
    out
}

/// every name `D:` or `N:` may cite in a graph
pub(super) fn other_names(space: Space, v: &Value) -> IndexSet<String> {
    let mut out: IndexSet<String> = IndexSet::new();
    let of = |key: &str| v.get_object(key).into_iter().flat_map(Object::iter);
    let ids = |key: &str| v.get_array(key).into_iter().flatten().filter_map(|x| x.get_str("id")).map(str::to_string);
    if space == Space::Domain {
        for (action, a) in of("actions") {
            out.insert(action.clone());
            out.extend(a.get_object("refusals").into_iter().flat_map(Object::keys).map(|c| format!("{action}.{c}")));
        }
        for (entity, e) in of("entities") {
            out.insert(entity.clone());
            out.extend(e.get_object("fields").into_iter().flat_map(Object::keys).map(|f| format!("{entity}.{f}")));
            if e.get("lifecycle").is_some() {
                out.insert(format!("{entity}.lifecycle"));
            }
        }
        out.extend(ids("invariants"));
        out.extend(policy_names(v));
    } else {
        for (key, _) in NAV_KEYS {
            out.extend(of(key).map(|(name, _)| name.clone()));
        }
        out.extend(of("frames").map(|(name, _)| format!("frame:{name}")));
        out.extend(ids("goals"));
        out.extend(entry_names(v));
    }
    out.extend(v.as_object().into_iter().flat_map(|o| o.keys().cloned()));
    out
}

/// `<action>.policy` of each action a policy lists
pub(super) fn policy_names(v: &Value) -> IndexSet<String> {
    let policies = v.get_array("policies").into_iter().flatten();
    policies.flat_map(|p| graph::strings(p.get("do"))).map(|a| format!("{a}.policy")).collect()
}

/// `<from>-><to>` of each entry
pub(super) fn entry_names(v: &Value) -> IndexSet<String> {
    let mut out = IndexSet::new();
    for e in v.get_array("entries").into_iter().flatten() {
        let Some(to) = e.get_str("to") else { continue };
        out.extend(froms(e).into_iter().map(|from| format!("{from}->{to}")));
    }
    out
}
