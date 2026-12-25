//! The symbol index (the desktop editor's plan, §5.1): every id a graph names, where it is given and where it is
//! named, as plain data. States, events, guards, effects and context variables of a flow; the nodes of its screens and
//! the keys of its catalog; a domain's actions, entities and invariants; a nav's pages and frames; flows, domains and
//! navs by id. Definition, references, hover, the outline, completion and rename read it (M1·5 to M1·7).
//!
//! It is read from the YAML tree by each value's path of keys, which the kind of file gives its meaning (SPEC.md §2
//! to §7, §13): under a flow's `states`, a key is a state, a string under its `on` a state too, and a guard an
//! expression (§3). A path decides it alone, so a part of a file read alone gives the symbols the whole file gives
//! there: T0 keeps each part's symbols with the part (`t0`), and a key typed reads the index again only where the file
//! changed.
//!
//! A symbol is placed on the name's own bytes. Where an expression names it (a guard, an assertion, a node's `when`), it
//! is an `Expression` mention, which a rename refuses, as the panel's `renameState` refuses (`referenced`); where it
//! stands alone as a value (`target: saved`, `in: [editing]`, `frame:site`'s `site`), a `Reference`.
//!
//! Each symbol carries its scope, the namespace its name lives in, given by where the file is: a flow's folder (its
//! flow.yaml, ui.yaml, catalog, needs.yaml and tutorial.yaml name one flow's states and nodes), a nav's folder, the
//! domain in a folder, the domain a flow's folder names (`domain:`), the graph a binding binds (`flow:` or `nav:`, the
//! binding anywhere in the workspace), or the whole workspace (flows, domains and navs by id). `Index::resolve` ties a
//! name to where it is given, across files.

use std::collections::HashMap;
use std::ops::Range as Span;
use std::sync::Arc;

use delurio_core::js::Value;
use delurio_core::nodepath;
use delurio_core::schemas::{SchemaKind, schema_kind_of};
use delurio_core::sources;
use delurio_core::yaml::{self, Node, Scalar};

use crate::t0::T0;
use crate::workspace::Snapshot;

/// what a name is
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// a flow, by its id: `id` of a flow.yaml; named by `invoke: { flow }`, `starts.flow`, a ui's `flow`, a tutorial's,
    /// a binding's, the `id` of its needs.yaml and a key of a product's gaps
    Flow,
    /// a domain, by its id: `id` of a domain file; named by a flow's `domain`
    Domain,
    /// a navigation graph, by its id: `id` of a nav.yaml (and of the generated file it extends); named by a binding's
    /// `nav`
    Nav,
    /// a state of a flow: a key of `states`
    State,
    /// an event of a flow: a key of a state's `on`, where the state handles it; named by a node's `emits`, `main`, a
    /// tutorial's `after`
    Event,
    /// a named guard: a key of `guards`
    Guard,
    /// a named effect: a key of `effects`
    Effect,
    /// a context variable: a key of `context`
    Variable,
    /// a name an expression reads, or a transition's `guard` names: a guard or a context variable, whichever the flow
    /// gives (SPEC.md §3); only ever named, never given
    Name,
    /// a node of a flow's screens: a key of a ui's `nodes`
    Node,
    /// a key of a catalog (`catalog/<locale>.json`), one per locale; named by a ui's `key`, `oneOf`, `task`, `changes`
    CatalogKey,
    /// an action of a domain: a key of `actions`
    Action,
    /// an entity of a domain: a key of `entities`
    Entity,
    /// an invariant of a domain: an `id` under `invariants`
    Invariant,
    /// a page of a nav: a key of `pages`
    Page,
    /// a frame of a nav: a key of `frames`; named by a page's `frame` and an entry's `from: frame:<frame>`
    Frame,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Flow => "flow",
            Kind::Domain => "domain",
            Kind::Nav => "nav",
            Kind::State => "state",
            Kind::Event => "event",
            Kind::Guard => "guard",
            Kind::Effect => "effect",
            Kind::Variable => "variable",
            Kind::Name => "name",
            Kind::Node => "node",
            Kind::CatalogKey => "catalog key",
            Kind::Action => "action",
            Kind::Entity => "entity",
            Kind::Invariant => "invariant",
            Kind::Page => "page",
            Kind::Frame => "frame",
        }
    }
}

/// how a place has a name
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// where the name is given
    Definition,
    /// where a value is the name alone: a rename writes the new name in its place
    Reference,
    /// where an expression (SPEC.md §3) reads the name: a rename refuses it
    Expression,
    /// where a nav's words are (SPEC.md §6): a catalog key where the catalog gives that key, plain words otherwise; a
    /// name only where it is given, and then a rename writes the new name in its place
    Words,
}

/// the namespace a name lives in
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    /// the graph in this folder: a flow's (flow.yaml, ui.yaml, its catalog, needs.yaml, tutorial.yaml) or a nav's
    Folder(Arc<str>),
    /// the domain whose files are in this folder
    DomainIn(Arc<str>),
    /// the domain the flow in this folder names with `domain:`
    DomainOf(Arc<str>),
    /// the graph the binding at this path binds (its `flow` or its `nav`), wherever the binding is: the namespace of
    /// that graph's folder (`Index::home`)
    Bound(Arc<str>),
    /// every graph: flows and domains by id
    Workspace,
}

/// one place that has a name: plain data, cheap to copy (its strings are shared)
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Symbol {
    pub kind: Kind,
    pub name: Arc<str>,
    pub scope: Scope,
    pub role: Role,
    /// the name's bytes in the file's text (a quoted name's without its quotes); for a name read in a scalar whose
    /// text is not its value (an escape, a block over lines), the scalar's
    pub bytes: Span<usize>,
}

/// the kinds of file the index reads
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Flow,
    Ui,
    Domain,
    Nav,
    Catalog,
    Needs,
    Tutorial,
    Binding,
    Gaps,
    Claims,
}

impl FileKind {
    /// the kind of a graph file, from its schema's kind and its name; None for one the index does not read
    pub fn of(path: &str, kind: Option<SchemaKind>) -> Option<FileKind> {
        match kind {
            Some(SchemaKind::Flow) => Some(FileKind::Flow),
            Some(SchemaKind::Ui) => Some(FileKind::Ui),
            Some(SchemaKind::Domain) => Some(FileKind::Domain),
            Some(SchemaKind::Nav) => Some(FileKind::Nav),
            Some(SchemaKind::Catalog) => Some(FileKind::Catalog),
            Some(SchemaKind::Needs) => Some(FileKind::Needs),
            Some(SchemaKind::Binding) => Some(FileKind::Binding),
            Some(SchemaKind::Gaps) => Some(FileKind::Gaps),
            Some(SchemaKind::Claims) => Some(FileKind::Claims),
            // names of the code, none of a graph's
            Some(SchemaKind::DomainExtract) => None,
            None => (nodepath::basename(path) == "tutorial.yaml").then_some(FileKind::Tutorial),
        }
    }
}

/// the symbols of a parsed text, whole or one part of a file: `prefix` is the path of keys above the text's root (a
/// part of a split value, `actions` for one action), `text` the text the document was parsed from; the symbols' bytes
/// are in it
pub fn symbols_of(path: &str, kind: FileKind, prefix: &[&str], doc: &yaml::Document, text: &str) -> Vec<Symbol> {
    let mut cx = Cx {
        kind,
        path: path.into(),
        folder: folder_of(path, kind).into(),
        units: Units::new(text),
        text,
        out: Vec::new(),
    };
    if let Some(node) = &doc.contents {
        let mut steps: Vec<Step> = prefix.iter().map(|k| Step::Key((*k).to_string())).collect();
        cx.walk(node, &mut steps);
    }
    cx.out
}

/// the folder of the graph a file is of: its own, but a catalog's (catalog/<locale>.json beside its ui.yaml or
/// nav.yaml)
fn folder_of(path: &str, kind: FileKind) -> String {
    let dir = nodepath::dirname(path);
    match kind {
        FileKind::Catalog => nodepath::dirname(&dir),
        _ => dir,
    }
}

/// the scope a name in a namespace has at a file of a kind (`Cx` gives each symbol its own so)
pub(crate) fn scope_at(path: &str, kind: FileKind, space: Space) -> Scope {
    let folder: Arc<str> = folder_of(path, kind).into();
    match (space, kind) {
        (Space::Folder, _) => Scope::Folder(folder),
        (Space::Domain, FileKind::Domain) => Scope::DomainIn(folder),
        (Space::Domain, _) => Scope::DomainOf(folder),
        (Space::Bound, _) => Scope::Bound(path.into()),
        (Space::Workspace, _) => Scope::Workspace,
    }
}

/// a step of a path of keys
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Key(String),
    Item(usize),
}

impl Step {
    fn is(&self, k: &str) -> bool {
        matches!(self, Step::Key(s) if s == k)
    }
}

/// a pattern of a path: a key, any key, an item, or the nth item
#[derive(Clone, Copy)]
enum P {
    K(&'static str),
    Any,
    Item,
    Nth(usize),
}

/// whether a path is the pattern
fn at(path: &[Step], pattern: &[P]) -> bool {
    path.len() == pattern.len()
        && path.iter().zip(pattern).all(|(s, p)| match (p, s) {
            (P::K(k), s) => s.is(k),
            (P::Any, Step::Key(_)) => true,
            (P::Item, Step::Item(_)) => true,
            (P::Nth(n), Step::Item(i)) => i == n,
            _ => false,
        })
}

/// whether a path starts with the pattern; the rest of it
fn under<'p>(path: &'p [Step], pattern: &[P]) -> Option<&'p [Step]> {
    (path.len() >= pattern.len() && at(&path[..pattern.len()], pattern)).then(|| &path[pattern.len()..])
}

/// the rest of a path inside a flow's transition: under a state's `on.<EVENT>` (or one of its list), or an item of
/// its `always`
fn in_transition(path: &[Step]) -> Option<&[Step]> {
    let rest = under(path, &[P::K("states"), P::Any, P::K("on"), P::Any])
        .or_else(|| under(path, &[P::K("states"), P::Any, P::K("always")]))?;
    match rest.first() {
        Some(Step::Item(_)) => Some(&rest[1..]),
        _ if under(path, &[P::K("states"), P::Any, P::K("always")]).is_some() => None,
        _ => Some(rest),
    }
}

/// the namespace a name at a place lives in, as the file's place gives it (`Scope`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Space {
    /// the graph in the file's folder
    Folder,
    /// the domain in the file's folder (a domain file), or the one its flow names
    Domain,
    /// the graph a binding binds
    Bound,
    /// every graph
    Workspace,
}

/// what a value at a path of keys says: a name alone, a name with a prefix or a suffix, or an expression that reads
/// names. The one table the index reads a file by and completion offers names by, so the two never disagree
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Says {
    /// the value is a name of the kind, in that namespace, in that role
    Alone(Kind, Space, Role),
    /// an edge's node, or `opener`: the node that opened the dialog (SPEC.md §4)
    NodeOrOpener,
    /// a transition's `guard`: the name of a guard or a context variable alone, or an expression
    Guard,
    /// an expression (SPEC.md §3): the guards and context variables it reads, the states it compares `state` with
    Expression,
    /// `<Entity>.<field>`: a node's `holds`
    EntityField,
    /// a nav entry's `from`: a page, or `frame:<frame>`
    PageOrFrame,
    /// a nav's words: a catalog key, or plain words (SPEC.md §6); read as the key when it is one word
    KeyOrWords,
}

/// what a key at a path of keys (the path of the map it is a key of) gives or names
pub(crate) fn key_says(kind: FileKind, path: &[Step]) -> Option<(Kind, Space, Role)> {
    let (def, r) = (Role::Definition, Role::Reference);
    match kind {
        FileKind::Flow => {
            if at(path, &[P::K("states")]) {
                Some((Kind::State, Space::Folder, def))
            } else if at(path, &[P::K("context")]) {
                Some((Kind::Variable, Space::Folder, def))
            } else if at(path, &[P::K("guards")]) {
                Some((Kind::Guard, Space::Folder, def))
            } else if at(path, &[P::K("effects")]) {
                Some((Kind::Effect, Space::Folder, def))
            } else if at(path, &[P::K("states"), P::Any, P::K("on")]) {
                Some((Kind::Event, Space::Folder, def))
            } else if at(path, &[P::K("failures")]) {
                Some((Kind::State, Space::Folder, r))
            } else if at(path, &[P::K("effects"), P::Any, P::K("set")]) || at(path, &[P::K("main"), P::K("given")]) {
                Some((Kind::Variable, Space::Folder, r))
            } else {
                None
            }
        }
        FileKind::Ui => {
            if at(path, &[P::K("nodes")]) {
                Some((Kind::Node, Space::Folder, def))
            } else if at(path, &[P::K("focus")]) {
                Some((Kind::State, Space::Folder, r))
            } else {
                None
            }
        }
        FileKind::Domain => {
            if at(path, &[P::K("entities")]) {
                Some((Kind::Entity, Space::Domain, def))
            } else if at(path, &[P::K("actions")]) {
                Some((Kind::Action, Space::Domain, def))
            } else {
                None
            }
        }
        FileKind::Nav => {
            if at(path, &[P::K("pages")]) {
                Some((Kind::Page, Space::Folder, def))
            } else if at(path, &[P::K("frames")]) {
                Some((Kind::Frame, Space::Folder, def))
            } else if at(path, &[P::K("extract"), P::K("titles")]) {
                Some((Kind::Page, Space::Folder, r))
            } else {
                None
            }
        }
        FileKind::Catalog => path.is_empty().then_some((Kind::CatalogKey, Space::Folder, def)),
        FileKind::Binding => {
            let b = Space::Bound;
            if at(path, &[P::K("states")]) || at(path, &[P::K("nodes"), P::Any, P::K("before")]) {
                Some((Kind::State, b, r))
            } else if at(path, &[P::K("nodes")]) {
                Some((Kind::Node, b, r))
            } else if at(path, &[P::K("events")]) || at(path, &[P::K("states"), P::Any, P::K("fail")]) {
                Some((Kind::Event, b, r))
            } else if at(path, &[P::K("effects")]) || at(path, &[P::K("scenarios"), P::Any, P::K("then")]) {
                // `effects` is by effect or by the action a state invokes: `Cx::key` gives an action there too
                Some((Kind::Effect, b, r))
            } else if at(path, &[P::K("scenarios"), P::Any, P::K("given")])
                || at(path, &[P::K("scenarios"), P::Any, P::K("then"), P::Any])
                || at(path, &[P::K("scenarios"), P::Any, P::K("then"), P::Any, P::Item])
            {
                Some((Kind::Variable, b, r))
            } else if at(path, &[P::K("pages")]) {
                Some((Kind::Page, b, r))
            } else if at(path, &[P::K("frames")]) {
                Some((Kind::Frame, b, r))
            } else {
                None
            }
        }
        FileKind::Gaps => at(path, &[P::K("gaps")]).then_some((Kind::Flow, Space::Workspace, r)),
        FileKind::Needs | FileKind::Tutorial | FileKind::Claims => None,
    }
}

/// whether a key at a path of keys is a nav entry's ends, `<from>-><to>` and its how or label (SPEC.md §6): a nav's
/// `extract.entries`, a nav binding's `entries`; the namespace of the pages and frames it names
pub(crate) fn entry_key(kind: FileKind, path: &[Step]) -> Option<Space> {
    match kind {
        FileKind::Nav if at(path, &[P::K("extract"), P::K("entries")]) => Some(Space::Folder),
        FileKind::Binding if at(path, &[P::K("entries")]) => Some(Space::Bound),
        _ => None,
    }
}

/// what a value at a path of keys says
pub(crate) fn value_says(kind: FileKind, path: &[Step]) -> Option<Says> {
    let last = path.last()?;
    let r = Role::Reference;
    let alone = |kind, space| Some(Says::Alone(kind, space, r));
    match kind {
        FileKind::Flow => {
            if at(path, &[P::K("id")]) {
                Some(Says::Alone(Kind::Flow, Space::Workspace, Role::Definition))
            } else if at(path, &[P::K("domain")]) {
                alone(Kind::Domain, Space::Workspace)
            } else if at(path, &[P::K("initial")]) || at(path, &[P::K("decisions"), P::Any, P::K("affects"), P::Item]) {
                alone(Kind::State, Space::Folder)
            } else if at(path, &[P::K("effects"), P::Any, P::K("havoc"), P::Item]) {
                alone(Kind::Variable, Space::Folder)
            } else if at(path, &[P::K("failures"), P::Any, P::K("from")])
                || at(path, &[P::K("states"), P::Any, P::K("invoke"), P::K("action")])
            {
                alone(Kind::Action, Space::Domain)
            } else if at(path, &[P::K("states"), P::Any, P::K("invoke"), P::K("flow")]) {
                alone(Kind::Flow, Space::Workspace)
            } else if at(path, &[P::K("main"), P::Item]) || at(path, &[P::K("main"), P::K("events"), P::Item]) {
                alone(Kind::Event, Space::Folder)
            } else if at(path, &[P::K("guards"), P::Any]) || at(path, &[P::K("assertions"), P::Item, P::K("never")]) {
                Some(Says::Expression)
            } else if let Some(rest) = in_transition(path) {
                if rest.is_empty() || at(rest, &[P::K("target")]) {
                    alone(Kind::State, Space::Folder)
                } else if at(rest, &[P::K("guard")]) {
                    Some(Says::Guard)
                } else if at(rest, &[P::K("effect"), P::Item]) || at(rest, &[P::K("effect")]) {
                    alone(Kind::Effect, Space::Folder)
                } else if at(rest, &[P::K("starts"), P::K("flow")]) {
                    alone(Kind::Flow, Space::Workspace)
                } else if at(rest, &[P::K("starts"), P::K("given"), P::Any]) {
                    Some(Says::Expression)
                } else {
                    None
                }
            } else {
                None
            }
        }
        FileKind::Ui => {
            let label =
                ["name", "text", "value"].into_iter().find_map(|k| under(path, &[P::K("nodes"), P::Any, P::K(k)]));
            if at(path, &[P::K("flow")]) {
                alone(Kind::Flow, Space::Workspace)
            } else if at(path, &[P::K("task"), P::K("key")]) || at(path, &[P::K("changes"), P::K("key")]) {
                alone(Kind::CatalogKey, Space::Folder)
            } else if let Some(rest) = label {
                if at(rest, &[P::K("key")]) || at(rest, &[P::K("oneOf"), P::Item]) {
                    alone(Kind::CatalogKey, Space::Folder)
                } else if at(rest, &[P::K("labelledBy")]) {
                    alone(Kind::Node, Space::Folder)
                } else {
                    None
                }
            } else if let Some(rest) = under(path, &[P::K("focus"), P::Any]) {
                focus_target(rest).then_some(Says::Alone(Kind::Node, Space::Folder, r))
            } else if ["in", "unless", "disabledIn", "readOnlyIn"].iter().any(|k| {
                at(path, &[P::K("nodes"), P::Any, P::K(k)]) || at(path, &[P::K("nodes"), P::Any, P::K(k), P::Item])
            }) {
                alone(Kind::State, Space::Folder)
            } else if at(path, &[P::K("nodes"), P::Any, P::K("when")])
                || at(path, &[P::K("nodes"), P::Any, P::K("disabledWhen")])
                || at(path, &[P::K("nodes"), P::Any, P::K("tone"), P::Any])
                || at(path, &[P::K("nodes"), P::Any, P::K("checked")])
            {
                // `checked` is an expression where it is a string, and true or false otherwise
                Some(Says::Expression)
            } else if at(path, &[P::K("nodes"), P::Any, P::K("emits")]) {
                alone(Kind::Event, Space::Folder)
            } else if let Some(rest) = ["whenGone", "whenStays", "initialFocus"]
                .into_iter()
                .find_map(|k| under(path, &[P::K("nodes"), P::Any, P::K(k)]))
            {
                focus_target(rest).then_some(Says::Alone(Kind::Node, Space::Folder, r))
            } else if at(path, &[P::K("nodes"), P::Any, P::K("holds")]) {
                Some(Says::EntityField)
            } else if let Some(rest) = under(path, &[P::K("edges"), P::Item]) {
                if at(rest, &[P::K("triggers"), P::Nth(1)]) {
                    alone(Kind::State, Space::Folder)
                } else if at(rest, &[P::K("labelledBy"), P::Item])
                    || at(rest, &[P::K("triggers"), P::Nth(0)])
                    || at(rest, &[P::K("returnsFocus"), P::Nth(0)])
                    || at(rest, &[P::K("returnsFocus"), P::Nth(1)])
                    || at(rest, &[P::K("returnsFocus"), P::Nth(1), P::Item])
                    || at(rest, &[P::K("whenGone")])
                    || at(rest, &[P::K("whenGone"), P::Item])
                {
                    Some(Says::NodeOrOpener)
                } else {
                    None
                }
            } else {
                None
            }
        }
        FileKind::Domain => {
            if at(path, &[P::K("id")]) {
                Some(Says::Alone(Kind::Domain, Space::Workspace, Role::Definition))
            } else if (last.is("references")
                && (under(path, &[P::K("entities")]).is_some() || under(path, &[P::K("actions")]).is_some()))
                || at(path, &[P::K("actions"), P::Any, P::K("result"), P::K("returns")])
                || at(path, &[P::K("entities"), P::Any, P::K("refs"), P::Any, P::K("target")])
            {
                alone(Kind::Entity, Space::Domain)
            } else if at(path, &[P::K("policies"), P::Item, P::K("do"), P::Item]) {
                alone(Kind::Action, Space::Domain)
            } else if at(path, &[P::K("policies"), P::Item, P::K("read"), P::Item])
                || at(path, &[P::K("policies"), P::Item, P::K("write"), P::Item])
            {
                alone(Kind::Entity, Space::Domain)
            } else if at(path, &[P::K("invariants"), P::Item, P::K("id")]) {
                Some(Says::Alone(Kind::Invariant, Space::Domain, Role::Definition))
            } else {
                None
            }
        }
        FileKind::Nav => {
            if at(path, &[P::K("id")]) {
                Some(Says::Alone(Kind::Nav, Space::Workspace, Role::Definition))
            } else if at(path, &[P::K("extract"), P::K("names"), P::Any]) {
                alone(Kind::Page, Space::Folder)
            } else if at(path, &[P::K("extract"), P::K("titles"), P::Any]) {
                alone(Kind::CatalogKey, Space::Folder)
            } else if at(path, &[P::K("pages"), P::Any, P::K("title")])
                || at(path, &[P::K("entries"), P::Item, P::K("label")])
                || at(path, &[P::K("extract"), P::K("entries"), P::Any, P::K("label")])
            {
                Some(Says::KeyOrWords)
            } else if at(path, &[P::K("pages"), P::Any, P::K("frame")]) {
                alone(Kind::Frame, Space::Folder)
            } else if at(path, &[P::K("entries"), P::Item, P::K("from")])
                || at(path, &[P::K("entries"), P::Item, P::K("from"), P::Item])
            {
                Some(Says::PageOrFrame)
            } else if at(path, &[P::K("entries"), P::Item, P::K("to")])
                || at(path, &[P::K("goals"), P::Item, P::K("page")])
            {
                alone(Kind::Page, Space::Folder)
            } else {
                None
            }
        }
        FileKind::Catalog => None,
        FileKind::Needs => {
            if at(path, &[P::K("id")]) {
                alone(Kind::Flow, Space::Workspace)
            } else if at(path, &[P::K("needs"), P::Item, P::K("evidence"), P::Item, P::K("state")]) {
                alone(Kind::State, Space::Folder)
            } else if at(path, &[P::K("needs"), P::Item, P::K("evidence"), P::Item, P::K("node")]) {
                alone(Kind::Node, Space::Folder)
            } else {
                None
            }
        }
        FileKind::Tutorial => {
            if at(path, &[P::K("flow")]) {
                alone(Kind::Flow, Space::Workspace)
            } else if at(path, &[P::K("steps"), P::Item, P::K("show")])
                || at(path, &[P::K("steps"), P::Item, P::K("end")])
            {
                alone(Kind::State, Space::Folder)
            } else if at(path, &[P::K("steps"), P::Item, P::K("focus")])
                || at(path, &[P::K("steps"), P::Item, P::K("focus"), P::Item])
                || at(path, &[P::K("steps"), P::Item, P::K("press")])
            {
                alone(Kind::Node, Space::Folder)
            } else if at(path, &[P::K("steps"), P::Item, P::K("after")])
                || at(path, &[P::K("steps"), P::Item, P::K("after"), P::Item])
            {
                alone(Kind::Event, Space::Folder)
            } else {
                None
            }
        }
        FileKind::Binding => {
            if at(path, &[P::K("flow")]) {
                alone(Kind::Flow, Space::Workspace)
            } else if at(path, &[P::K("nav")]) {
                alone(Kind::Nav, Space::Workspace)
            } else if at(path, &[P::K("scenarios"), P::Any, P::K("walks"), P::Item, P::Item]) {
                alone(Kind::Event, Space::Bound)
            } else {
                None
            }
        }
        FileKind::Gaps => None,
        FileKind::Claims => at(path, &[P::K("claims"), P::Any, P::Any, P::K("flows"), P::Item]).then_some(Says::Alone(
            Kind::Flow,
            Space::Workspace,
            r,
        )),
    }
}

/// UTF-16 offsets of a text, in bytes
struct Units {
    /// the byte offset of each UTF-16 unit, and of the end; empty for an ASCII text, where they are the same
    bytes: Vec<u32>,
}

impl Units {
    fn new(text: &str) -> Units {
        if text.is_ascii() {
            return Units { bytes: Vec::new() };
        }
        let mut bytes = Vec::with_capacity(text.len() + 1);
        for (i, c) in text.char_indices() {
            for _ in 0..c.len_utf16() {
                bytes.push(i as u32);
            }
        }
        bytes.push(text.len() as u32);
        Units { bytes }
    }

    fn byte(&self, unit: usize) -> usize {
        if self.bytes.is_empty() { unit } else { self.bytes.get(unit).copied().map_or(usize::MAX, |b| b as usize) }
    }
}

struct Cx<'t> {
    kind: FileKind,
    path: Arc<str>,
    folder: Arc<str>,
    units: Units,
    text: &'t str,
    out: Vec<Symbol>,
}

impl Cx<'_> {
    fn walk(&mut self, node: &Node, path: &mut Vec<Step>) {
        match node {
            Node::Map(m) => {
                for pair in &m.items {
                    let key = pair.key_string();
                    if let Some(Node::Scalar(k)) = &pair.key {
                        self.key(path, &key, k);
                    }
                    path.push(Step::Key(key));
                    if let Some(value) = &pair.value {
                        self.walk(value, path);
                    }
                    path.pop();
                }
            }
            Node::Seq(s) => {
                for (i, item) in s.items.iter().enumerate() {
                    path.push(Step::Item(i));
                    self.walk(item, path);
                    path.pop();
                }
            }
            Node::Scalar(s) => self.value(path, s),
            Node::Alias(_) => {}
        }
    }

    fn folder(&self) -> Scope {
        Scope::Folder(self.folder.clone())
    }

    fn domain(&self) -> Scope {
        match self.kind {
            FileKind::Domain => Scope::DomainIn(self.folder.clone()),
            _ => Scope::DomainOf(self.folder.clone()),
        }
    }

    /// the bytes of a scalar's source, and its text there when that is its value as it is (a plain scalar on one
    /// line, or a quoted one with no escape): then a name in it is placed at its own bytes
    fn source(&self, s: &Scalar) -> (Span<usize>, Option<usize>) {
        let [a, b, _] = s.range;
        let (start, end) = (self.units.byte(a), self.units.byte(b));
        if start > end || end > self.text.len() {
            return (0..0, None);
        }
        let raw = &self.text[start..end];
        let Value::String(value) = &s.value else { return (start..end, (raw.trim_end() == raw).then_some(start)) };
        let inner = match raw.as_bytes().first() {
            Some(b'\'' | b'"') if raw.len() >= 2 => (&raw[1..raw.len() - 1], start + 1),
            _ => (raw, start),
        };
        (start..end, (inner.0 == value).then_some(inner.1))
    }

    fn push(&mut self, kind: Kind, name: &str, scope: Scope, role: Role, bytes: Span<usize>) {
        if !name.is_empty() {
            self.out.push(Symbol { kind, name: name.into(), scope, role, bytes });
        }
    }

    /// a scalar that is a name alone
    fn alone(&mut self, kind: Kind, s: &Scalar, scope: Scope, role: Role) {
        let Value::String(name) = &s.value else {
            if let Value::Number(_) | Value::Bool(_) = s.value {
                let (span, at) = self.source(s);
                let name = delurio_core::js::to_js_string(&s.value);
                let bytes = at.map_or(span, |at| at..at + name.len());
                self.push(kind, &name, scope, role, bytes);
            }
            return;
        };
        let (span, at) = self.source(s);
        let bytes = at.map_or(span, |at| at..at + name.len());
        self.push(kind, name, scope, role, bytes);
    }

    /// a scalar that is a name with a prefix or a suffix: `frame:<f>`, `<Entity>.<field>`; the name's part of it
    fn part_of(&mut self, kind: Kind, s: &Scalar, scope: Scope, from: usize, name: &str) {
        let (span, at) = self.source(s);
        let bytes = at.map_or(span, |at| at + from..at + from + name.len());
        self.push(kind, name, scope, Role::Reference, bytes);
    }

    fn scope(&self, space: Space) -> Scope {
        match space {
            Space::Folder => self.folder(),
            Space::Domain => self.domain(),
            Space::Bound => Scope::Bound(self.path.clone()),
            Space::Workspace => Scope::Workspace,
        }
    }

    /// a key that gives or names something
    fn key(&mut self, path: &[Step], key: &str, k: &Scalar) {
        if let Some((kind, space, role)) = key_says(self.kind, path) {
            let scope = self.scope(space);
            let (span, start) = self.source(k);
            let bytes = start.map_or(span, |at| at..at + key.len());
            self.push(kind, key, scope.clone(), role, bytes.clone());
            // a binding's `effects` is by effect, or by the action a state invokes (SPEC.md §7): which, only the flow
            // and its domain tell, so the key names both, and `Index::at` takes the one that is given
            if self.kind == FileKind::Binding && at(path, &[P::K("effects")]) {
                self.push(Kind::Action, key, scope, role, bytes);
            }
        } else if let Some(space) = entry_key(self.kind, path) {
            self.entry_ends(k, key, space);
        }
    }

    /// a nav entry's ends as a key, `<from>-><to>` then its how or label: the page or `frame:<frame>` it starts at, the
    /// page it opens
    fn entry_ends(&mut self, k: &Scalar, key: &str, space: Space) {
        let Some((from, rest)) = key.split_once("->") else { return };
        let to = rest.split(' ').next().unwrap_or("");
        let scope = self.scope(space);
        match from.strip_prefix("frame:") {
            Some(frame) => self.part_of(Kind::Frame, k, scope.clone(), "frame:".len(), frame),
            None => self.part_of(Kind::Page, k, scope.clone(), 0, from),
        }
        self.part_of(Kind::Page, k, scope, from.len() + "->".len(), to);
    }

    /// a value that gives or names something
    fn value(&mut self, path: &[Step], s: &Scalar) {
        match value_says(self.kind, path) {
            Some(Says::Alone(kind, space, role)) => self.alone(kind, s, self.scope(space), role),
            Some(Says::NodeOrOpener) => {
                if !matches!(&s.value, Value::String(v) if v == "opener") {
                    self.alone(Kind::Node, s, self.folder(), Role::Reference);
                }
            }
            Some(Says::Guard) => self.guard(s),
            Some(Says::Expression) => self.expression(s),
            Some(Says::EntityField) => {
                if let Value::String(v) = &s.value
                    && let Some((entity, _)) = v.split_once('.')
                {
                    self.part_of(Kind::Entity, s, self.domain(), 0, entity);
                }
            }
            Some(Says::KeyOrWords) => {
                if let Value::String(v) = &s.value
                    && !v.chars().any(char::is_whitespace)
                {
                    self.alone(Kind::CatalogKey, s, self.folder(), Role::Words);
                }
            }
            Some(Says::PageOrFrame) => match &s.value {
                Value::String(v) if v.starts_with("frame:") => {
                    let name = v["frame:".len()..].to_string();
                    self.part_of(Kind::Frame, s, self.folder(), "frame:".len(), &name);
                }
                _ => self.alone(Kind::Page, s, self.folder(), Role::Reference),
            },
            None => {}
        }
    }

    /// a transition's `guard`: the name of a guard (or a context variable) alone, or an expression
    fn guard(&mut self, s: &Scalar) {
        match &s.value {
            Value::String(v) if is_name(v) => self.alone(Kind::Name, s, self.folder(), Role::Reference),
            _ => self.expression(s),
        }
    }

    /// the names an expression reads (SPEC.md §3): guards and context variables, and the states it compares `state`
    /// with
    fn expression(&mut self, s: &Scalar) {
        let Value::String(src) = &s.value else { return };
        let (span, at) = self.source(s);
        let place = |r: Span<usize>| at.map_or(span.clone(), |at| at + r.start..at + r.end);
        let toks = lex(src);
        let mut states: Vec<Span<usize>> = Vec::new();
        for (i, t) in toks.iter().enumerate() {
            match t.tok {
                Tok::Name if src[t.at.clone()] == *"state" => {
                    // `state == 'x'`, `state != 'x'`, `state in [..]`, `state not in [..]`
                    let mut j = i + 1;
                    if toks.get(j).is_some_and(|t| t.tok == Tok::Name && src[t.at.clone()] == *"not") {
                        j += 1;
                    }
                    match toks.get(j) {
                        Some(t) if t.tok == Tok::Op => {
                            if let Some(lit) = toks.get(j + 1).filter(|t| t.tok == Tok::Str) {
                                states.push(lit.inner());
                            }
                        }
                        Some(t)
                            if t.tok == Tok::Name
                                && src[t.at.clone()] == *"in"
                                && toks.get(j + 1).is_some_and(|t| t.tok == Tok::Open) =>
                        {
                            for t in toks[j + 2..].iter().take_while(|t| t.tok != Tok::Close) {
                                if t.tok == Tok::Str {
                                    states.push(t.inner());
                                }
                            }
                        }
                        _ => {}
                    }
                    // `'x' == state`
                    if i >= 2 && toks[i - 1].tok == Tok::Op && toks[i - 2].tok == Tok::Str {
                        states.push(toks[i - 2].inner());
                    }
                }
                Tok::Name => {
                    let name = &src[t.at.clone()];
                    if !KEYWORDS.contains(&name) && !name.contains('.') {
                        let bytes = place(t.at.clone());
                        self.push(Kind::Name, name, self.folder(), Role::Expression, bytes);
                    }
                }
                _ => {}
            }
        }
        for r in states {
            let name = src[r.clone()].to_string();
            let bytes = place(r);
            self.push(Kind::State, &name, self.folder(), Role::Expression, bytes);
        }
    }
}

/// whether the rest of a path under a focus key (`focus.<state>`, `whenGone`, …) is a node: the target itself, an item
/// of a list of them, or `node` of `{ node, row }`
fn focus_target(rest: &[Step]) -> bool {
    rest.is_empty() || at(rest, &[P::Item]) || at(rest, &[P::K("node")]) || at(rest, &[P::Item, P::K("node")])
}

/// the words of the expression language that are not names (SPEC.md §3)
pub(crate) const KEYWORDS: [&str; 8] = ["or", "and", "not", "in", "true", "false", "null", "state"];

/// a name of the expression language, as its tokenizer reads one
pub(crate) fn is_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !KEYWORDS.contains(&s)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tok {
    Op,
    Open,
    Close,
    Other,
    Str,
    Num,
    Name,
}

pub(crate) struct Token {
    pub(crate) tok: Tok,
    pub(crate) at: Span<usize>,
}

impl Token {
    /// a string literal's text, without its quotes
    fn inner(&self) -> Span<usize> {
        self.at.start + 1..self.at.end.saturating_sub(1).max(self.at.start + 1)
    }
}

/// the tokens of an expression as delurio-core's tokenizer reads them (`expr.rs`), with their bytes; what it cannot read
/// ends the list
pub(crate) fn lex(src: &str) -> Vec<Token> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let start = i;
        let tok = match c {
            b' ' | b'\t' | b'\n' | b'\r' => {
                i += 1;
                continue;
            }
            b'=' | b'!' if b.get(i + 1) == Some(&b'=') => {
                i += 2;
                Tok::Op
            }
            b'[' | b'(' => {
                i += 1;
                Tok::Open
            }
            b']' | b')' => {
                i += 1;
                Tok::Close
            }
            b',' => {
                i += 1;
                Tok::Other
            }
            b'\'' | b'"' => match src[i + 1..].find(c as char) {
                Some(e) => {
                    i += e + 2;
                    Tok::Str
                }
                None => break,
            },
            b'-' | b'0'..=b'9' => {
                i += 1;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                Tok::Num
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
                    i += 1;
                }
                Tok::Name
            }
            _ => break,
        };
        out.push(Token { tok, at: start..i });
    }
    out
}

/// a kind as `resolve` reads it: a guard, a context variable and a name an expression reads are one
pub(crate) fn family(kind: Kind) -> Kind {
    match kind {
        Kind::Name | Kind::Guard | Kind::Variable => Kind::Name,
        k => k,
    }
}

/// every file of a workspace the index reads, in path order: the graph files `delurio check` reads (`graph_files`,
/// through the snapshot's buffers, with its skips) but bindings and gaps, and each flow's tutorial.yaml
pub fn files(snap: &Snapshot) -> Vec<String> {
    snap.reading(|| {
        let mut all = Vec::new();
        delurio_core::check::graph_files(snap.root(), &mut all);
        let mut out = Vec::new();
        for f in all {
            let flow = nodepath::basename(&f) == "flow.yaml";
            let tutorial = flow.then(|| nodepath::join2(&nodepath::dirname(&f), "tutorial.yaml"));
            if FileKind::of(&f, schema_kind_of(&f)).is_some() {
                out.push(f);
            }
            out.extend(tutorial.filter(|t| sources::is_file(t)));
        }
        out.sort();
        out.dedup();
        out
    })
}

/// the symbols of every file of a workspace, by file, and where each name is given
#[derive(Clone, Debug, Default)]
pub struct Index {
    files: HashMap<String, Vec<Symbol>>,
    /// the files that give a name of a kind, as many times as they give it
    given: HashMap<(Kind, Arc<str>), Vec<String>>,
}

/// a symbol and the file it is in
pub type Located<'a> = (&'a str, &'a Symbol);

impl Index {
    pub fn new() -> Index {
        Index::default()
    }

    /// every file of the snapshot the index reads (`files`), its symbols as T0 gives them: the index a server starts
    /// with, before a buffer is opened; a file it no longer finds is dropped
    pub fn read_all(&mut self, t0: &mut T0, snap: &Snapshot) {
        let files = files(snap);
        let gone: Vec<String> = self.files.keys().filter(|f| files.binary_search(f).is_err()).cloned().collect();
        for f in gone {
            self.set(&f, Vec::new());
        }
        for f in &files {
            self.set(f, t0.symbols(snap, f));
        }
    }

    /// a file's symbols, given again (as T0 gives them: `T0::symbols`); none drops the file
    pub fn set(&mut self, path: &str, symbols: Vec<Symbol>) {
        // a key typed seldom gives or takes a name: then where the names are given stays
        let given = |s: &&Symbol| s.role == Role::Definition;
        if let Some(old) = self.files.get_mut(path)
            && !symbols.is_empty()
            && old
                .iter()
                .filter(given)
                .map(|s| (s.kind, &s.name))
                .eq(symbols.iter().filter(given).map(|s| (s.kind, &s.name)))
        {
            *old = symbols;
            return;
        }
        if let Some(old) = self.files.remove(path) {
            for s in old.iter().filter(|s| s.role == Role::Definition) {
                let key = (s.kind, s.name.clone());
                if let Some(files) = self.given.get_mut(&key) {
                    if let Some(i) = files.iter().position(|f| f == path) {
                        files.swap_remove(i);
                    }
                    if files.is_empty() {
                        self.given.remove(&key);
                    }
                }
            }
        }
        for s in symbols.iter().filter(|s| s.role == Role::Definition) {
            self.given.entry((s.kind, s.name.clone())).or_default().push(path.to_string());
        }
        if !symbols.is_empty() {
            self.files.insert(path.to_string(), symbols);
        }
    }

    /// every place a name of a kind is given, with its file
    fn definitions(&self, kind: Kind, name: &Arc<str>) -> Vec<Located<'_>> {
        let Some(files) = self.given.get(&(kind, name.clone())) else { return Vec::new() };
        let mut paths: Vec<&str> = files.iter().map(String::as_str).collect();
        paths.sort_unstable();
        paths.dedup();
        paths
            .into_iter()
            .flat_map(|p| {
                let path = self.files.get_key_value(p).map_or(p, |(k, _)| k.as_str());
                self.file(p)
                    .iter()
                    .filter(move |s| s.role == Role::Definition && s.kind == kind && s.name == *name)
                    .map(move |s| (path, s))
            })
            .collect()
    }

    /// the files under a folder that have names
    pub fn files_under(&self, dir: &str) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str).filter(move |f| f.strip_prefix(dir).is_some_and(|r| r.starts_with('/')))
    }

    pub fn file(&self, path: &str) -> &[Symbol] {
        self.files.get(path).map_or(&[], Vec::as_slice)
    }

    /// every symbol, with its file
    pub fn all(&self) -> impl Iterator<Item = Located<'_>> {
        self.files.iter().flat_map(|(path, syms)| syms.iter().map(move |s| (path.as_str(), s)))
    }

    /// the symbol at a byte offset of a file: the one whose name holds it (or ends at it, a caret after a name); of two
    /// on the same bytes (a binding's `effects` key, an effect or an action), the one that is given
    pub fn at(&self, path: &str, offset: usize) -> Option<&Symbol> {
        let syms = self.file(path);
        // a nav's words are a name only where the catalog gives it
        let named = |s: &&Symbol| s.role != Role::Words || !self.resolve(s).is_empty();
        let holding = syms.iter().filter(|s| s.bytes.start <= offset && offset < s.bytes.end).filter(named);
        let found = holding.clone().map(|s| s.bytes.len()).min().and_then(|len| {
            let same: Vec<&Symbol> = holding.filter(|s| s.bytes.len() == len).collect();
            match same.as_slice() {
                [one] => Some(*one),
                _ => same.iter().find(|s| !self.resolve(s).is_empty()).or(same.first()).copied(),
            }
        });
        found.or_else(|| syms.iter().filter(named).find(|s| s.bytes.end == offset && s.bytes.start < offset))
    }

    /// the namespace a name of a kind in a scope lives in: a binding's names are its graph's, in that graph's folder
    /// (and a binding's action in the domain its flow names); any other scope is its own. A binding whose graph is
    /// given nowhere keeps its own
    pub fn home(&self, scope: &Scope, kind: Kind) -> Scope {
        let Scope::Bound(file) = scope else { return scope.clone() };
        let bound = self.file(file).iter().find(|s| {
            matches!(s.kind, Kind::Flow | Kind::Nav) && s.role == Role::Reference && s.scope == Scope::Workspace
        });
        let folder = bound.and_then(|b| self.definitions(b.kind, &b.name).first().map(|(p, _)| nodepath::dirname(p)));
        match folder {
            Some(dir) if matches!(kind, Kind::Action | Kind::Entity | Kind::Invariant) => Scope::DomainOf(dir.into()),
            Some(dir) => Scope::Folder(dir.into()),
            None => scope.clone(),
        }
    }

    /// the domain a scope's names are in: the folder of the domain's files, for `DomainIn` and `DomainOf`; None for
    /// a flow that names no domain, or names one no file gives
    pub fn domain_folder(&self, scope: &Scope) -> Option<String> {
        match scope {
            Scope::DomainIn(dir) => Some(dir.to_string()),
            Scope::DomainOf(dir) => {
                let flow = nodepath::join2(dir, "flow.yaml");
                let id = self.file(&flow).iter().find(|s| s.kind == Kind::Domain && s.role == Role::Reference)?;
                let given = self.definitions(Kind::Domain, &id.name);
                // a domain sits in one folder (SPEC.md §1): the one beside the flow first
                given
                    .iter()
                    .find(|(p, _)| *nodepath::dirname(p) == **dir)
                    .or(given.first())
                    .map(|(p, _)| nodepath::dirname(p))
            }
            _ => None,
        }
    }

    /// whether two places name one thing: the same name, of one kind (a guard, a context variable and a name an
    /// expression reads are one kind here, as `resolve` reads them), in one namespace: the same folder, the workspace,
    /// or one domain, which a flow names and a domain's folder holds. A name given nowhere is one thing in its scope:
    /// a misspelt state's places are each other's
    pub fn same_thing(&self, a: &Symbol, b: &Symbol) -> bool {
        family(a.kind) == family(b.kind)
            && a.name == b.name
            && self.same_namespace(&self.home(&a.scope, a.kind), &self.home(&b.scope, b.kind))
    }

    /// whether two scopes are one namespace: the same, or one domain, which a flow names and a domain's folder holds
    pub(crate) fn same_namespace(&self, a: &Scope, b: &Scope) -> bool {
        a == b
            || matches!((a, b), (Scope::DomainIn(_) | Scope::DomainOf(_), Scope::DomainIn(_) | Scope::DomainOf(_)))
                && self.domain_folder(a).is_some_and(|d| Some(d) == self.domain_folder(b))
    }

    /// the names of some kinds given where a name of `scope` is looked for (as `resolve` looks), each once, where it is
    /// given first: in the order of their files (a domain's domain.yaml first) and places. One pass over the symbols
    pub(crate) fn given_in(&self, kinds: &[Kind], scope: &Scope) -> Vec<Located<'_>> {
        let scope = &self.home(scope, kinds.first().copied().unwrap_or(Kind::Name));
        let domain = self.domain_folder(scope);
        let mut out: Vec<Located> = self
            .all()
            .filter(|(_, s)| s.role == Role::Definition && kinds.contains(&s.kind))
            .filter(|(_, s)| match (&s.scope, scope) {
                (Scope::Workspace, Scope::Workspace) => true,
                (Scope::Folder(a), Scope::Folder(b)) => a == b,
                (Scope::DomainIn(a), Scope::DomainIn(_) | Scope::DomainOf(_)) => domain.as_deref() == Some(&**a),
                _ => false,
            })
            .collect();
        let order = |(p, s): &Located| (nodepath::basename(p) != "domain.yaml", p.to_string(), s.bytes.start);
        out.sort_by_cached_key(order);
        let mut seen = std::collections::HashSet::new();
        out.retain(|(_, s)| seen.insert(s.name.clone()));
        out
    }

    /// every place a name of a kind (or of its family: a guard, a context variable, a name an expression reads) is
    /// given or named in a namespace (`same_namespace`), in the order of their files and places. One pass over the
    /// symbols, each domain a scope names found once
    pub(crate) fn named_in(&self, kind: Kind, scope: &Scope) -> Vec<Located<'_>> {
        let scope = &self.home(scope, kind);
        let domain = self.domain_folder(scope);
        let mut folders: HashMap<Scope, Option<String>> = HashMap::new();
        let mut out: Vec<Located> = Vec::new();
        for (p, s) in self.all() {
            if family(s.kind) != family(kind) {
                continue;
            }
            let home = match &s.scope {
                Scope::Bound(_) => std::borrow::Cow::Owned(self.home(&s.scope, s.kind)),
                other => std::borrow::Cow::Borrowed(other),
            };
            let same = *home == *scope
                || match (&*home, scope) {
                    (Scope::DomainIn(_) | Scope::DomainOf(_), Scope::DomainIn(_) | Scope::DomainOf(_)) => {
                        domain.is_some()
                            && *folders.entry(home.clone().into_owned()).or_insert_with(|| self.domain_folder(&home))
                                == domain
                    }
                    _ => false,
                };
            if same {
                out.push((p, s));
            }
        }
        out.sort_by(|(p, s), (q, t)| p.cmp(q).then(s.bytes.start.cmp(&t.bytes.start)));
        out
    }

    /// every place that names what a symbol names, in the order of their files and places: where it is named alone
    /// and where an expression reads it, and with `given` where it is given too. The same places from any of them
    /// (`same_thing`), and the definitions among them are `resolve`'s
    pub fn references(&self, symbol: &Symbol, given: bool) -> Vec<Located<'_>> {
        let mut out: Vec<Located> = self
            .all()
            .filter(|(_, s)| {
                s.name == symbol.name && (given || s.role != Role::Definition) && self.same_thing(s, symbol)
            })
            .collect();
        out.sort_by(|(p, s), (q, t)| p.cmp(q).then(s.bytes.start.cmp(&t.bytes.start)));
        out
    }

    /// whether a definition's scope is the one a name of `scope` lives in
    fn same_scope(&self, defined: &Scope, named: &Scope) -> bool {
        match (defined, named) {
            (Scope::Workspace, Scope::Workspace) => true,
            (Scope::Folder(a), Scope::Folder(b)) => a == b,
            (Scope::DomainIn(_), Scope::DomainIn(_) | Scope::DomainOf(_)) => {
                self.domain_folder(defined).is_some_and(|d| Some(d) == self.domain_folder(named))
            }
            _ => false,
        }
    }

    /// where the name a symbol has is given: the definitions of its kind and its name in its scope, in the order of
    /// their files and places. A `Name` is a guard's or a context variable's; an event is given where each state
    /// handles it; a catalog key once per locale; a domain in each of its files, domain.yaml first, and an entity or an
    /// action in each file of its domain that writes of it (SPEC.md §5, a domain split across files)
    pub fn resolve(&self, symbol: &Symbol) -> Vec<Located<'_>> {
        let named = self.home(&symbol.scope, symbol.kind);
        let kinds: &[Kind] = match symbol.kind {
            Kind::Name | Kind::Guard | Kind::Variable => &[Kind::Guard, Kind::Variable],
            k => std::slice::from_ref(match k {
                Kind::Flow => &Kind::Flow,
                Kind::Domain => &Kind::Domain,
                Kind::Nav => &Kind::Nav,
                Kind::State => &Kind::State,
                Kind::Event => &Kind::Event,
                Kind::Effect => &Kind::Effect,
                Kind::Node => &Kind::Node,
                Kind::CatalogKey => &Kind::CatalogKey,
                Kind::Action => &Kind::Action,
                Kind::Entity => &Kind::Entity,
                Kind::Invariant => &Kind::Invariant,
                Kind::Page => &Kind::Page,
                Kind::Frame => &Kind::Frame,
                Kind::Name | Kind::Guard | Kind::Variable => unreachable!("matched above"),
            }),
        };
        let mut out: Vec<Located> = kinds
            .iter()
            .flat_map(|&k| self.definitions(k, &symbol.name))
            .filter(|(_, s)| self.same_scope(&s.scope, &named))
            .collect();
        let order = |(p, s): &Located| (nodepath::basename(p) != "domain.yaml", p.to_string(), s.bytes.start);
        out.sort_by_key(order);
        out
    }
}
