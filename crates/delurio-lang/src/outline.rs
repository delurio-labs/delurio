//! A file's outline (the desktop editor's plan, §5.1: "document symbols: the outline: states, events, ui nodes"):
//! every name the file gives, in its order, each one inside the one it is written in: a flow's context variables,
//! guards, effects and states, and under each state the events it handles; a ui's nodes; a domain's entities,
//! actions and invariants; a nav's frames and pages; a catalog's keys.
//!
//! The names are T0's (`T0::symbols`, the ones `Role::Definition` marks). Each has its name's bytes and the bytes of
//! all it holds, read from the indentation as YAML's block style writes it: a key at the start of its line holds the
//! lines below it indented further (blank and comment lines among them say nothing), up to the last of them. A name
//! inside a value on one line (`on: { DONE: saved, SAVE: saving }`, an invariant's `id`) holds itself alone.

use std::ops::Range as Span;

use delurio_core::js::Value;

use crate::index::{Kind, Role, Symbol};
use crate::t0::T0;
use crate::workspace::{Snapshot, key};

/// one name of a file's outline
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outline {
    pub name: String,
    pub kind: Kind,
    /// a word on it: a state's title, a node's type and role, a guard's expression, an action's route
    pub detail: Option<String>,
    /// all it holds (LSP's `range`)
    pub bytes: Span<usize>,
    /// its name (LSP's `selectionRange`), inside `bytes`
    pub name_bytes: Span<usize>,
    pub children: Vec<Outline>,
}

/// the outline of a file in the snapshot; empty for a file that gives no name (a needs file, a tutorial, one that is
/// no graph)
pub fn outline(t0: &mut T0, snap: &Snapshot, path: &str) -> Vec<Outline> {
    let path = key(path);
    let Some(text) = snap.text(&path) else { return Vec::new() };
    let mut given: Vec<Symbol> = t0
        .symbols(snap, &path)
        .into_iter()
        .filter(|s| s.role == Role::Definition && !matches!(s.kind, Kind::Flow | Kind::Domain | Kind::Nav))
        .collect();
    if given.is_empty() {
        return Vec::new();
    }
    given.sort_by_key(|s| s.bytes.start);
    let mut flat: Vec<Outline> = given
        .into_iter()
        .map(|s| {
            let bytes = extent(&text, &s.bytes);
            Outline {
                name: s.name.to_string(),
                kind: s.kind,
                detail: None,
                bytes,
                name_bytes: s.bytes,
                children: Vec::new(),
            }
        })
        .collect();
    // each inside the last one before it that holds it
    let mut roots: Vec<Outline> = Vec::new();
    let mut open: Vec<Outline> = Vec::new();
    for o in flat.drain(..) {
        while let Some(top) = open.last() {
            if top.bytes.start <= o.bytes.start && o.bytes.end <= top.bytes.end {
                break;
            }
            let done = open.pop().expect("the last one");
            match open.last_mut() {
                Some(parent) => parent.children.push(done),
                None => roots.push(done),
            }
        }
        open.push(o);
    }
    while let Some(done) = open.pop() {
        match open.last_mut() {
            Some(parent) => parent.children.push(done),
            None => roots.push(done),
        }
    }
    if let Some(value) = t0.value(snap, &path) {
        for o in &mut roots {
            described(&value, o, None);
        }
    }
    roots
}

/// each name's detail, read from the file's value; an event's from the state it is inside
fn described(v: &Value, o: &mut Outline, parent: Option<&str>) {
    o.detail = detail(v, o.kind, &o.name, parent);
    for c in &mut o.children {
        described(v, c, (o.kind == Kind::State).then_some(o.name.as_str()));
    }
}

/// the bytes a name holds: from its line's first character to the end of the last line indented further below it,
/// for a key that starts its line (after its indent, a `- ` or a quote); else the name's own bytes
fn extent(text: &str, name: &Span<usize>) -> Span<usize> {
    let Some(before) = text.get(..name.start) else { return name.clone() };
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let lead = &text[line_start..name.start];
    let indent = lead.len() - lead.trim_start_matches(' ').len();
    let starts_line = matches!(lead.trim_start_matches(' '), "" | "\"" | "'" | "- " | "- \"" | "- '");
    if !starts_line {
        return name.clone();
    }
    let first_end = text[name.end..].find('\n').map_or(text.len(), |i| name.end + i);
    let mut end = first_end;
    let mut at = first_end;
    while at < text.len() {
        let next = at + 1;
        let line_end = text[next..].find('\n').map_or(text.len(), |i| next + i);
        let line = text[next..line_end].trim_end_matches('\r');
        let content = line.trim_start_matches(' ');
        if !(content.is_empty() || content.starts_with('#')) {
            if line.len() - content.len() <= indent {
                break;
            }
            end = next + line.len();
        }
        at = line_end;
    }
    let end = end.max(name.end);
    // a line's `\r` is not held
    let end = if text[..end].ends_with('\r') { end - 1 } else { end };
    line_start + indent..end.max(name.end)
}

/// a value's words: a string as it is, on one line; a number or a boolean as JavaScript writes it
fn one_line(v: &Value) -> Option<String> {
    let w = match v {
        Value::String(s) => s.clone(),
        Value::Number(_) | Value::Bool(_) => v.to_js_string(),
        Value::Array(items) => items.iter().filter_map(one_line).collect::<Vec<_>>().join(", "),
        _ => return None,
    };
    let w = w.split_whitespace().collect::<Vec<_>>().join(" ");
    (!w.is_empty()).then_some(w)
}

/// the word an outline shows beside a name, read from the file's value; an event's is where its state's
/// transitions on it go
fn detail(v: &Value, kind: Kind, name: &str, state: Option<&str>) -> Option<String> {
    let at = |keys: &[&str]| keys.iter().try_fold(v, |v, k| v.get(k));
    match kind {
        Kind::State => at(&["states", name, "title"]).and_then(one_line),
        Kind::Event => {
            let t = at(&["states", state?, "on", name])?;
            let target = |t: &Value| match t {
                Value::String(s) => Some(s.clone()),
                t => t.get("target").and_then(one_line),
            };
            match t {
                Value::Array(list) => {
                    let all: Vec<String> = list.iter().filter_map(target).collect();
                    (!all.is_empty()).then(|| format!("→ {}", all.join(" | ")))
                }
                t => target(t).map(|w| format!("→ {w}")),
            }
        }
        Kind::Guard => at(&["guards", name]).and_then(one_line),
        Kind::Variable => at(&["context", name, "values"]).and_then(one_line),
        Kind::Effect => None,
        Kind::Node => {
            let n = at(&["nodes", name])?;
            let words: Vec<String> = ["type", "role"].iter().filter_map(|k| n.get(k).and_then(one_line)).collect();
            (!words.is_empty()).then(|| words.join(" · "))
        }
        Kind::CatalogKey => v.get(name).and_then(one_line),
        Kind::Action => {
            let a = at(&["actions", name])?;
            a.get("route")
                .and_then(one_line)
                .or_else(|| a.get("serverFn").and_then(one_line).map(|m| format!("server function {m}")))
                .or_else(|| a.get("title").and_then(one_line))
        }
        Kind::Entity => at(&["entities", name, "title"]).and_then(one_line),
        Kind::Invariant => {
            v.get_array("invariants")?.iter().find(|i| i.get_str("id") == Some(name))?.get("rule").and_then(one_line)
        }
        Kind::Page => {
            let p = at(&["pages", name])?;
            p.get("route").and_then(one_line).or_else(|| p.get("title").and_then(one_line))
        }
        Kind::Frame => at(&["frames", name, "title"]).and_then(one_line),
        Kind::Flow | Kind::Domain | Kind::Nav | Kind::Name => None,
    }
    .map(|w| if w.chars().count() > 80 { format!("{}…", w.chars().take(79).collect::<String>()) } else { w })
}
