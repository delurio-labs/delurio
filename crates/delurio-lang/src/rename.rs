//! Rename (F2), as F(lsp.serve) `renaming` says (the desktop editor's plan, §5.1): every place in every file that
//! names the id alone gets the new name, as one edit the editor applies as one undo step; where an expression names
//! it, or a read-only file does, the rename is refused and the answer names those places, as the panel's
//! `renameState` refuses (`referenced`).
//!
//! The places are the symbol index's (`index`): the definitions and the references of the thing the name at the caret
//! names (`Index::references`), across the workspace's files, a binding's and a product's gaps among them; a nav's
//! words where they are the key renamed. A place is rewritten only where its text is the name as it is: one written
//! with an escape, or folded over lines, is refused, since the new name alone cannot be put in its place.
//!
//! The new name must be one every place of the thing takes: the schemas' rule where it is given (`schema`), a text
//! that stands as it is in a plain YAML scalar (in a block or inside `{ }` and `[ ]`), a quoted one and a JSON key, and
//! that YAML reads back as that text (not a number, true, false or null), a name of the expression language for a
//! guard or a context variable, and not given already where the old one lives. The names the format gives a meaning (an invoke's `DONE` and `FAIL.<class>`, `NAVIGATE`, a nav's `start`)
//! are not renamed, nor is anything renamed to them.

use std::fmt::Write as _;

use delurio_core::js::Value;
use delurio_core::nodepath;
use delurio_core::schemas::SchemaKind;
use delurio_core::yaml;

use crate::find::Location;
use crate::index::{self, Index, Kind, Role, Step, Symbol, family};
use crate::pos::Encoding;
use crate::schema;
use crate::workspace::{Snapshot, key};

/// why a rename is refused
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// no name the engine reads stands at the caret
    NoName,
    /// the new name is not one its places take: why
    Invalid(String),
    /// the format gives the name, or the new one, its meaning: which
    Meaning(String),
    /// an expression names it (a guard, an assertion, a `when`): the places
    InExpression(Vec<Location>),
    /// a file that names it is generated or read-only: the places
    ReadOnly(Vec<Location>),
    /// a place writes it so that the new name cannot simply take its place (an escape, a block over lines): the places
    NotPlain(Vec<Location>),
    /// the new name is given already where the old one lives: where
    Taken(Vec<Location>),
}

impl Refusal {
    /// LSP's words for it (a `ResponseError`'s message): what is refused and, where places are, each as
    /// `<path from the root>:<line>`
    pub fn message(&self, snap: &Snapshot) -> String {
        let (why, places) = match self {
            Refusal::NoName => return "nothing that can be renamed stands here".to_string(),
            Refusal::Invalid(why) => return format!("the new name cannot be given: {why}"),
            Refusal::Meaning(why) => return why.clone(),
            Refusal::InExpression(p) => ("an expression names it, and a rename does not rewrite expressions", p),
            Refusal::ReadOnly(p) => ("a generated or read-only file names it", p),
            Refusal::NotPlain(p) => ("a place writes it with an escape or over lines", p),
            Refusal::Taken(p) => ("the new name is given already", p),
        };
        let mut out = format!("not renamed: {why}:");
        for l in places {
            let line = l.range_in(snap, Encoding::Utf16).map_or(0, |r| r.start.line + 1);
            let path = l.path.strip_prefix(snap.root()).map_or(&*l.path, |p| p.trim_start_matches('/'));
            let _ = write!(out, " {path}:{line}");
        }
        out
    }
}

/// a rename the editor applies as one edit: the name, its kind, and every place to write the new name in, in the order
/// of their files and places
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rename {
    pub kind: Kind,
    pub from: String,
    pub to: String,
    pub places: Vec<Location>,
}

impl Rename {
    /// each file's text with the new name in its places: the files in path order, with the text the snapshot has
    pub fn texts(&self, snap: &Snapshot) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for (i, l) in self.places.iter().enumerate() {
            if i > 0 && self.places[i - 1].path == l.path {
                continue;
            }
            let Some(text) = snap.text(&l.path) else { continue };
            let mut new = String::with_capacity(text.len());
            let mut at = 0;
            for p in self.places[i..].iter().take_while(|p| p.path == l.path) {
                new.push_str(&text[at..p.bytes.start]);
                new.push_str(&self.to);
                at = p.bytes.end;
            }
            new.push_str(&text[at..]);
            out.push((l.path.clone(), new));
        }
        out
    }
}

/// the name at a byte offset of a file, when it may be renamed (LSP's `prepareRename`): its place, its kind and its
/// name; else why not, as `rename` would refuse it whatever the new name. `read_only` says which files the editor
/// cannot write (outside the folder, not writable); generated files are read-only whatever it says
pub fn prepare(
    index: &Index,
    snap: &Snapshot,
    path: &str,
    offset: usize,
    read_only: &dyn Fn(&str) -> bool,
) -> Result<(Location, Kind, String), Refusal> {
    let path = key(path);
    let at = index.at(&path, offset).ok_or(Refusal::NoName)?;
    places(index, snap, at, read_only)?;
    let place = Location { path, bytes: at.bytes.clone() };
    Ok((place, at.kind, at.name.to_string()))
}

/// every place to write `to` in for the name at a byte offset of a file, or why the rename is refused. A new name equal
/// to the old one renames nothing
pub fn rename(
    index: &Index,
    snap: &Snapshot,
    path: &str,
    offset: usize,
    to: &str,
    read_only: &dyn Fn(&str) -> bool,
) -> Result<Rename, Refusal> {
    let path = key(path);
    let at = index.at(&path, offset).ok_or(Refusal::NoName)?;
    let kind = kind_of(index, at);
    allowed(kind, to)?;
    meaning(kind, &at.name)?;
    if *at.name == *to {
        return Ok(Rename { kind, from: to.to_string(), to: to.to_string(), places: Vec::new() });
    }
    let places = places(index, snap, at, read_only)?;
    let probe = Symbol { name: to.into(), bytes: 0..0, ..at.clone() };
    let taken: Vec<Location> = index.resolve(&probe).into_iter().map(|(p, s)| location(p, s)).collect();
    if !taken.is_empty() {
        return Err(Refusal::Taken(taken));
    }
    Ok(Rename { kind, from: at.name.to_string(), to: to.to_string(), places })
}

/// the kind a name is renamed as: a name an expression reads or a `guard` names is the guard's or the context
/// variable's it resolves to, a guard's when it resolves to none
fn kind_of(index: &Index, at: &Symbol) -> Kind {
    match at.kind {
        Kind::Name => index.resolve(at).first().map_or(Kind::Guard, |(_, s)| s.kind),
        k => k,
    }
}

fn location(path: &str, s: &Symbol) -> Location {
    Location { path: path.to_string(), bytes: s.bytes.clone() }
}

/// every place to write the new name in, or why they cannot all be written
fn places(
    index: &Index,
    snap: &Snapshot,
    at: &Symbol,
    read_only: &dyn Fn(&str) -> bool,
) -> Result<Vec<Location>, Refusal> {
    meaning(kind_of(index, at), &at.name)?;
    // a nav's words are the key only where the key is given
    let given = !index.resolve(at).is_empty();
    let all: Vec<(&str, &Symbol)> =
        index.references(at, true).into_iter().filter(|(_, s)| given || s.role != Role::Words).collect();
    let refuse = |pick: &dyn Fn(&str, &Symbol) -> bool| -> Vec<Location> {
        let mut out: Vec<Location> = all.iter().filter(|(p, s)| pick(p, s)).map(|(p, s)| location(p, s)).collect();
        out.dedup();
        out
    };
    let expressions = refuse(&|_, s| s.role == Role::Expression);
    if !expressions.is_empty() {
        return Err(Refusal::InExpression(expressions));
    }
    let read_only = refuse(&|p, _| generated(p) || read_only(p));
    if !read_only.is_empty() {
        return Err(Refusal::ReadOnly(read_only));
    }
    let not_plain = refuse(&|p, s| snap.text(p).is_none_or(|t| t.get(s.bytes.clone()) != Some(&*s.name)));
    if !not_plain.is_empty() {
        return Err(Refusal::NotPlain(not_plain));
    }
    let mut out: Vec<Location> = all.iter().map(|(p, s)| location(p, s)).collect();
    out.sort_by(|a, b| a.path.cmp(&b.path).then(a.bytes.start.cmp(&b.bytes.start)));
    out.dedup();
    Ok(out)
}

/// a file a tool writes, which a person's edit would be lost from: the extractor's nav, and what `delurio extract` writes
/// of a domain (SPEC.md §5, Generated from the code)
fn generated(path: &str) -> bool {
    let name = nodepath::basename(path);
    name == "nav.extracted.yaml" || name.ends_with(".generated.yaml")
}

/// the names the format gives a meaning (SPEC.md §2, §6): an invoke's outcomes, leaving the page, a nav's first page
fn meaning(kind: Kind, name: &str) -> Result<(), Refusal> {
    let kept = match kind {
        Kind::Event => name == "DONE" || name == "NAVIGATE" || name == "FAIL" || name.starts_with("FAIL."),
        Kind::Page => name == "start",
        _ => false,
    };
    if kept {
        return Err(Refusal::Meaning(format!("`{name}` is a {} the format gives its meaning", kind.as_str())));
    }
    Ok(())
}

/// whether `to` may be the name of a thing of a kind: written plainly, a name of the expression language for a guard or
/// a context variable, and what the schemas allow where such a thing is given
fn allowed(kind: Kind, to: &str) -> Result<(), Refusal> {
    let invalid = |why: String| Err(Refusal::Invalid(why));
    if to.is_empty() {
        return invalid("the new name is empty".to_string());
    }
    if let Some(c) = to.chars().find(|c| c.is_whitespace() || c.is_control() || "\"'\\,[]{}#&*!|>%@`".contains(*c)) {
        return invalid(format!("`{c}` in `{to}`: a name is written plainly, with no space, quote, bracket or comma"));
    }
    if to.starts_with(['-', '?', ':']) || to.ends_with(':') {
        return invalid(format!("`{to}`: YAML reads a name that starts with `-`, `?` or `:`, or ends with `:`, apart"));
    }
    if !matches!(yaml::read_yaml(to), Ok(Value::String(s)) if s == to) {
        return invalid(format!("`{to}` is read as another value than its text (a number, true, false or null)"));
    }
    if family(kind) == Kind::Name && !index::is_name(to) {
        return invalid(format!("`{to}` is not a name an expression reads (SPEC.md §3)"));
    }
    meaning(kind, to)?;
    let (schema, path, key): (SchemaKind, Vec<Step>, bool) = match kind {
        Kind::Flow => (SchemaKind::Flow, vec![k("id")], false),
        Kind::Domain => (SchemaKind::Domain, vec![k("id")], false),
        Kind::Nav => (SchemaKind::Nav, vec![k("id")], false),
        Kind::State => (SchemaKind::Flow, vec![k("states")], true),
        Kind::Event => (SchemaKind::Flow, vec![k("states"), k("a"), k("on")], true),
        Kind::Guard | Kind::Name => (SchemaKind::Flow, vec![k("guards")], true),
        Kind::Variable => (SchemaKind::Flow, vec![k("context")], true),
        Kind::Effect => (SchemaKind::Flow, vec![k("effects")], true),
        Kind::Node => (SchemaKind::Ui, vec![k("nodes")], true),
        Kind::CatalogKey => (SchemaKind::Catalog, Vec::new(), true),
        Kind::Action => (SchemaKind::Domain, vec![k("actions")], true),
        Kind::Entity => (SchemaKind::Domain, vec![k("entities")], true),
        Kind::Invariant => (SchemaKind::Domain, vec![k("invariants"), Step::Item(0), k("id")], false),
        Kind::Page => (SchemaKind::Nav, vec![k("pages")], true),
        Kind::Frame => (SchemaKind::Nav, vec![k("frames")], true),
    };
    schema::name_allowed(schema, &path, key, to).map_err(Refusal::Invalid)
}

fn k(s: &str) -> Step {
    Step::Key(s.to_string())
}
