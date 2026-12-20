//! Completion (the desktop editor's plan, §5.1: "completion: ids in scope, keys the schema allows at the place, catalog
//! keys, ARIA roles for `role:`"; F(lsp.serve)'s need `outline-and-completion`): what may be written at the caret.
//!
//! The place is read from the text as it is being typed, which is often no YAML yet: the word at the caret is put
//! aside for a marker, and the part of the file the caret is in (T0's parts: a top-level key, or one key of a split
//! value, such as one state) is parsed with it. The YAML reader is the check's own and reads on past an error, so the
//! marker comes out as a key (`ini` typed on a line of its own, `{ target: saved, ef }`) or a value (`target: sa`,
//! `- ed`, `in: [editing, sa]`, inside an expression), at its path of keys.
//!
//! At that path the file's kind says what may stand there, from the tables the symbol index reads the file by
//! (`index::key_says`, `index::value_says`), so that completion offers a name only where the index would read one:
//! - a name that is named there (`target:`, `emits:`, `invoke: { action }`, a ui's `key:`): every name of that kind
//!   given in its namespace (the flow's folder, the domain the flow names, the workspace), each once;
//! - a name that is given there (a key of `states`, of a state's `on`, of `nodes`, of a catalog): the names of that kind
//!   named in the namespace that the map does not give yet, such as a state a transition goes to that no key gives, or
//!   an event a screen sends that this state does not handle;
//! - inside an expression (a guard, a node's `when`), the flow's guards and context variables, and its states inside
//!   the quotes of `state == '…'` and `state in […]`; a node's `holds`, the domain's entities, then their fields; a nav
//!   entry's `from`, its pages and `frame:`s;
//! - the keys the file's schema allows in the map there, but the ones it has (`schema`), and the values it allows
//!   there (an `enum`, a `const`, true and false); a context variable's `any` and values where one is given it (its
//!   `initial`, an effect's `set`); the domain's actors for `by:` and a policy's `actor:`;
//! - for `role:`, the WAI-ARIA 1.2 roles the schema lists, each with its category; for a catalog key, its words in the
//!   catalog the file names; a nav page's title, which may be a catalog key.
//!
//! Each item says what it is, a word on it, and the text that takes the place of the word at the caret (`bytes`).
//! What an id is in full is its hover where it is given (`describe`), for an editor that asks for it when an item is
//! chosen (LSP's `completionItem/resolve`). The items are in the order they are best offered: those whose label starts
//! with what is typed first, then the ones that hold its letters in order; one that holds neither is not offered.

use std::ops::Range as Span;

use delurio_core::js::{self, Value};
use delurio_core::nodepath;
use delurio_core::schemas::{SchemaKind, schema_kind_of};
use delurio_core::yaml::{self, Node, YamlMap};

use crate::find::Location;
use crate::hover;
use crate::index::{self, FileKind, Index, Kind, Located, Role, Says, Scope, Space, Step, Tok};
use crate::schema::{self, Shape};
use crate::t0::{self, T0};
use crate::workspace::{Snapshot, key};

/// what may be written at a place
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    /// the bytes an item's `insert` replaces: the word at the caret, before and after it
    pub bytes: Span<usize>,
    pub items: Vec<Item>,
}

/// one thing that may be written
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// what is shown, and matched against what is typed
    pub label: String,
    pub what: What,
    /// a word on it: an id's kind and the file it is given in, a key's shape, a catalog key's words, a role's category
    pub detail: Option<String>,
    /// Markdown: a key's or a value's words in the schema
    pub documentation: Option<String>,
    /// the text written in place of `bytes`
    pub insert: String,
    /// where an id is given, for `describe`
    pub given: Option<Location>,
}

/// what an item is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// an id a graph gives or names
    Id(Kind),
    /// a key the schema allows
    Key,
    /// a value the schema allows, or a word of the format (`opener`)
    Value,
    /// a WAI-ARIA role
    Role,
}

/// what an id an item offers is, said where it is given (its hover there); None for an item that is no id
pub fn describe(index: &Index, t0: &mut T0, snap: &Snapshot, item: &Item) -> Option<String> {
    let given = item.given.as_ref()?;
    hover::hover(index, t0, snap, &given.path, given.bytes.start).map(|h| h.markdown)
}

/// what may be written at a byte offset of a file in the snapshot; None for a file that is no graph, or a place in it
/// where nothing is offered (a comment, a word of a title)
pub fn complete(index: &Index, t0: &mut T0, snap: &Snapshot, path: &str, offset: usize) -> Option<Completion> {
    let path = key(path);
    let text = snap.text(&path)?;
    let kind = snap.reading(|| schema_kind_of(&path));
    let file = FileKind::of(&path, kind);
    if kind.is_none() && file.is_none() {
        return None;
    }
    let place = place(&text, kind, offset)?;
    // the schemas that hold there, read against the value of the part the caret is in; and against the file's value
    // for the levels above the part (a nav's, a binding's top), when an `if` there asks and the text is YAML
    let held = kind.map(|kind| {
        let data: Vec<Option<&Value>> = place.data.iter().map(Option::as_ref).collect();
        let mut undecided = false;
        let held = schema::at(kind, &place.path, &data, &mut undecided);
        if !undecided || place.above == 0 {
            return held;
        }
        let Some(whole) = t0.value(snap, &path) else { return held };
        let data: Vec<Option<&Value>> = (0..=place.path.len())
            .map(|i| match place.data.get(i) {
                Some(Some(v)) => Some(v),
                _ if i < place.above => walk(&whole, &place.path[..i]),
                _ => None,
            })
            .collect();
        schema::at(kind, &place.path, &data, &mut undecided)
    });
    let held = held.unwrap_or_default();
    let mut cx = Cx { index, t0, snap, path: &path, file, kind, place: &place, items: Vec::new() };
    if place.key {
        cx.ids_for_key();
        cx.schema_keys(&held, false);
    } else {
        cx.ids_for_value();
        cx.variable_values();
        cx.actors();
        cx.catalog_words();
        cx.schema_values(&held);
        if place.item {
            cx.schema_keys(&held, true);
        }
    }
    let items = ranked(cx.items, &place.typed);
    Some(Completion { bytes: place.word.clone(), items })
}

/// the marker the word at the caret is put aside for, to parse the text around it: a plain scalar, in any place
const MARK: &str = "zzDelurioCaretzz";

/// where the caret is, as the text around it reads
#[derive(Debug)]
struct Place {
    /// the path of keys of the map whose key is typed, or of the value typed
    path: Vec<Step>,
    /// a key is typed
    key: bool,
    /// the word at the caret, in bytes of the text
    word: Span<usize>,
    /// the word's text before the caret
    typed: String,
    /// a value's text before the word: an expression's start, `frame:`
    before: String,
    /// in quotes
    quoted: bool,
    /// in a flow collection (`{ … }`, `[ … ]`)
    flow: bool,
    /// a list's item, alone after its `- `: it may also be the first key of a map
    item: bool,
    /// a key is typed that a colon follows already
    colon: bool,
    /// the other keys of the map a key is typed in
    siblings: Vec<String>,
    /// the value at the path's first steps, as far as the part read holds it (the typed key or value left out)
    data: Vec<Option<Value>>,
    /// how many of the path's first levels the part read does not hold whole (the file's value gives them)
    above: usize,
}

/// a character of a word at the caret: an id, a key, a catalog key (`Nav.yourAccount`), an event (`FAIL.denied`), a
/// value such as `delurio-graph/0`
fn word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/')
}

fn place(text: &str, kind: Option<SchemaKind>, offset: usize) -> Option<Place> {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let start = text[..offset].char_indices().rev().find(|(_, c)| !word_char(*c)).map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[offset..].char_indices().find(|(_, c)| !word_char(*c)).map_or(text.len(), |(i, _)| offset + i);
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i);
    let lead = &text[line_start..start];
    // a comment: nothing to offer
    if comment_before(lead) {
        return None;
    }
    let colon = text[end..].trim_start_matches([' ', '\t']).starts_with(':');
    // `- ` alone before the word: a list's item
    let item = lead.ends_with(' ') && !lead.trim().is_empty() && lead.split_whitespace().all(|w| w == "-");
    let typed = text[start..offset].to_string();
    // the part of the text the caret is in: T0's (a top-level key, or one key of a split value), else the whole text
    let pieces = kind.and_then(|k| t0::pieces(k, text).ok()).unwrap_or_default();
    let at_piece = pieces.iter().rposition(|p| t0::offset_in(text, p.text) <= start);
    let piece = at_piece.map(|i| &pieces[i]);
    // the keys of the other parts at a level: the top-level keys, or a split value's
    let keys_beside = |parent: Option<&str>| -> Vec<String> {
        pieces
            .iter()
            .enumerate()
            .filter(|(i, p)| Some(*i) != at_piece && p.parent == parent)
            .filter_map(|(_, p)| part_key(p.text))
            .collect()
    };
    if lead.is_empty() && kind != Some(SchemaKind::Catalog) && piece.is_some_and(|p| p.parent.is_some()) {
        // a key at the left edge, inside a split value's part: a top-level key
        return Some(Place {
            path: Vec::new(),
            key: true,
            word: start..end,
            typed,
            before: String::new(),
            quoted: false,
            flow: false,
            item: false,
            colon,
            siblings: keys_beside(None),
            data: Vec::new(),
            above: 1,
        });
    }
    let (from, local, prefix) = match piece {
        Some(p) => {
            let from = t0::offset_in(text, p.text);
            let prefix: Vec<Step> = p.parent.map(|k| Step::Key(k.to_string())).into_iter().collect();
            (from, p.text, prefix)
        }
        None => (0, text, Vec::new()),
    };
    let (lstart, lend) = (start - from, end - from);
    let mut read = read_at(local, lstart, lend, "", &prefix)?;
    // a word alone on its line that the next line's words were read into (`ini` above `invoke: …` reads as the key
    // `ini invoke`), or that is all its part holds (a part is one key): a key, its colon not typed yet
    let swallowed = !read.after.is_empty() && text[end..line_end].trim().is_empty();
    if (swallowed || (!read.key && read.steps.len() == prefix.len()))
        && let Some(again) = read_at(local, lstart, lend, ":", &prefix)
    {
        read = again;
    }
    let mut siblings = read.siblings;
    if read.key && read.steps.len() == prefix.len() {
        // the map the key is typed in is the one T0 cut into parts: its other keys are in the other parts
        siblings.extend(keys_beside(piece.and_then(|p| p.parent)));
    }
    // the value at each level the part holds, the typed key or value left out
    let mut value = read.value;
    let rel = &read.steps[prefix.len()..];
    let typed_at = if read.key { rel.len() } else { rel.len().saturating_sub(1) };
    if let Some(Value::Object(o)) = walk_mut(&mut value, &rel[..typed_at]) {
        let k = if read.key { String::new() } else { key_of(rel.last()) };
        let gone: Vec<String> = o.keys().filter(|x| x.contains(MARK) || **x == k).cloned().collect();
        for g in gone {
            o.remove(&g);
        }
    }
    // a top-level part holds its key's value whole, a split value's part one key's value, the whole text all
    let above = if piece.is_some() { prefix.len() + 1 } else { 0 };
    let mut data: Vec<Option<Value>> = vec![None; above];
    for i in above..=read.steps.len() {
        data.push(walk(&value, &rel[..i - prefix.len()]).cloned());
    }
    if !read.key
        && let Some(last) = data.last_mut()
    {
        *last = None;
    }
    Some(Place {
        path: read.steps,
        key: read.key,
        word: start..end,
        typed,
        before: read.before,
        quoted: read.quoted,
        flow: read.flow,
        item: item && !read.key && !read.flow,
        colon,
        siblings,
        data,
        above,
    })
}

/// a part of the text read with the marker for its bytes `start..end`, `suffix` after it
struct Reading {
    /// the path of keys to the marker's map (a key) or to its value, from the file's top
    steps: Vec<Step>,
    key: bool,
    flow: bool,
    quoted: bool,
    /// the marker's scalar's value before it, and after it
    before: String,
    after: String,
    /// the other keys of the marker's map
    siblings: Vec<String>,
    /// the part's value
    value: Value,
}

fn read_at(local: &str, start: usize, end: usize, suffix: &str, prefix: &[Step]) -> Option<Reading> {
    let patched = format!("{}{MARK}{suffix}{}", &local[..start], &local[end..]);
    let parsed = yaml::parse_document(&patched);
    let at = patched[..start].encode_utf16().count();
    let mut steps = prefix.to_vec();
    let found = find(parsed.doc.contents.as_ref()?, at, &mut steps, false)?;
    let raw = &patched[byte_at(&patched, found.scalar.range[0])..];
    let Value::String(v) = &found.scalar.value else { return None };
    let i = v.find(MARK)?;
    let siblings = match (found.key, found.map) {
        (true, Some(m)) => m.items.iter().filter(|p| !holds_mark(p.key.as_ref())).map(|p| p.key_string()).collect(),
        _ => Vec::new(),
    };
    Some(Reading {
        key: found.key,
        flow: found.flow,
        quoted: raw.starts_with(['\'', '"']),
        before: v[..i].to_string(),
        after: v[i + MARK.len()..].to_string(),
        siblings,
        value: parsed.doc.to_js(),
        steps,
    })
}

/// whether a `#` before the word on its line starts a comment: at the line's start or after a space, outside quotes
fn comment_before(lead: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut prev = ' ';
    for c in lead.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '#' && (prev == ' ' || prev == '\t') => return true,
            None if (c == '\'' || c == '"') && matches!(prev, ' ' | '\t' | '[' | '{' | ',' | ':') => quote = Some(c),
            None => {}
        }
        prev = c;
    }
    false
}

/// the key a part gives: its first line's, before its colon, its quotes taken off
fn part_key(part: &str) -> Option<String> {
    let line = part.lines().map(str::trim_start).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    let (k, _) = line.split_once(':')?;
    let k = k.trim_end();
    let unquoted = k.strip_prefix(['\'', '"']).and_then(|k| k.strip_suffix(['\'', '"']));
    Some(unquoted.unwrap_or(k).to_string())
}

fn key_of(step: Option<&Step>) -> String {
    match step {
        Some(Step::Key(k)) => k.clone(),
        _ => String::new(),
    }
}

/// the byte offset of a UTF-16 offset of a text
fn byte_at(text: &str, units: usize) -> usize {
    js::byte_at16(text, units).min(text.len())
}

fn holds_mark(node: Option<&Node>) -> bool {
    matches!(node, Some(Node::Scalar(s)) if matches!(&s.value, Value::String(v) if v.contains(MARK)))
}

/// the marker's scalar in a parsed text, and where it is
struct Found<'d> {
    scalar: &'d yaml::Scalar,
    /// it is a key of `map`
    key: bool,
    map: Option<&'d YamlMap>,
    /// the collection it is in is a flow collection
    flow: bool,
}

/// the scalar that holds the marker, which starts at UTF-16 offset `at`; `steps` gets the path to it (to its map, for
/// a key)
fn find<'d>(node: &'d Node, at: usize, steps: &mut Vec<Step>, flow: bool) -> Option<Found<'d>> {
    let len = MARK.len();
    let holds = |r: [usize; 3]| r[0] <= at && at + len <= r[1].max(r[2]);
    match node {
        Node::Map(m) => {
            for pair in &m.items {
                if let Some(k) = &pair.key
                    && holds(k.range())
                {
                    let Node::Scalar(s) = k else { return None };
                    return Some(Found { scalar: s, key: true, map: Some(m), flow: m.flow });
                }
                if let Some(v) = &pair.value
                    && holds(v.range())
                {
                    steps.push(Step::Key(pair.key_string()));
                    return find(v, at, steps, m.flow);
                }
            }
            None
        }
        Node::Seq(s) => {
            let (i, item) = s.items.iter().enumerate().find(|(_, item)| holds(item.range()))?;
            steps.push(Step::Item(i));
            find(item, at, steps, s.flow)
        }
        Node::Scalar(s) if holds(s.range) => Some(Found { scalar: s, key: false, map: None, flow }),
        _ => None,
    }
}

fn walk<'v>(v: &'v Value, path: &[Step]) -> Option<&'v Value> {
    path.iter().try_fold(v, |v, s| match s {
        Step::Key(k) => v.get(k),
        Step::Item(i) => v.index(*i),
    })
}

fn walk_mut<'v>(v: &'v mut Value, path: &[Step]) -> Option<&'v mut Value> {
    path.iter().try_fold(v, |v, s| match s {
        Step::Key(k) => v.get_mut(k),
        Step::Item(i) => v.as_array_mut().and_then(|a| a.get_mut(*i)),
    })
}

struct Cx<'a> {
    index: &'a Index,
    t0: &'a mut T0,
    snap: &'a Snapshot,
    path: &'a str,
    file: Option<FileKind>,
    kind: Option<SchemaKind>,
    place: &'a Place,
    items: Vec<Item>,
}

impl Cx<'_> {
    fn scope(&self, space: Space) -> Option<Scope> {
        Some(index::scope_at(self.path, self.file?, space))
    }

    /// whether a symbol is the word being typed: the index reads the text as it is, the typed word with it
    fn typed_here(&self, (p, s): &Located) -> bool {
        *p == self.path
            && s.bytes.start < self.place.word.end
            && self.place.word.start < s.bytes.end.max(s.bytes.start + 1)
    }

    fn id(&mut self, kind: Kind, (p, s): Located, detail: Option<String>) {
        let label = s.name.to_string();
        let mut words = vec![kind.as_str().to_string()];
        // a catalog key's locale is in its words
        if p != self.path && kind != Kind::CatalogKey {
            words.push(format!("in {}", nodepath::basename(p)));
        }
        if let Some(d) = detail {
            words.push(d);
        }
        let insert = self.scalar_text(&label);
        let given = (s.role == Role::Definition).then(|| Location { path: p.to_string(), bytes: s.bytes.clone() });
        self.items.push(Item {
            label,
            what: What::Id(kind),
            detail: Some(words.join(" · ")),
            documentation: None,
            insert,
            given,
        });
    }

    /// the names given in a namespace, for a place that names one
    fn given(&mut self, kinds: &[Kind], scope: &Scope) {
        let index = self.index;
        for (p, s) in index.given_in(kinds, scope) {
            let detail = self.detail_of(s.kind, p, &s.name);
            self.id(s.kind, (p, s), detail);
        }
    }

    /// the names named in a namespace that a map does not give yet, for a key that gives one of `kind`; not one given
    /// as another kind of its family (a context variable's name, for a guard)
    fn named(&mut self, kind: Kind, scope: &Scope) {
        let index = self.index;
        let mut seen: Vec<&str> = self.place.siblings.iter().map(String::as_str).collect();
        for located in index.named_in(kind, scope) {
            let (p, s) = located;
            if self.typed_here(&located) || seen.contains(&&*s.name) {
                continue;
            }
            if s.role == Role::Definition && s.kind != kind {
                continue;
            }
            if index::family(kind) == Kind::Name && index.resolve(s).iter().any(|(_, d)| d.kind != kind) {
                continue;
            }
            seen.push(&s.name);
            let detail = self.detail_of(kind, p, &s.name);
            self.id(kind, (p, s), detail);
        }
    }

    fn ids_for_key(&mut self) {
        let Some(file) = self.file else { return };
        let Some((kind, space, role)) = index::key_says(file, &self.place.path) else { return };
        let Some(scope) = self.scope(space) else { return };
        match role {
            Role::Definition => self.named(kind, &scope),
            _ => {
                let siblings = self.place.siblings.clone();
                let before = self.items.len();
                self.given(&kinds_of(kind), &scope);
                // a binding's `effects` is by effect, or by the action a state invokes (SPEC.md §7)
                if file == FileKind::Binding && self.place.path == [Step::Key("effects".to_string())] {
                    self.given(&[Kind::Action], &scope);
                }
                let mut i = before;
                while i < self.items.len() {
                    if siblings.contains(&self.items[i].label) {
                        self.items.remove(i);
                    } else {
                        i += 1;
                    }
                }
            }
        }
    }

    fn ids_for_value(&mut self) {
        let Some(file) = self.file else { return };
        let Some(says) = index::value_says(file, &self.place.path) else { return };
        let folder = || index::scope_at(self.path, file, Space::Folder);
        // a name stands alone in its value: nothing before the word but `frame:` of a nav entry's `from`
        let alone = self.place.before.is_empty();
        match says {
            _ if !alone && !matches!(says, Says::Guard | Says::Expression | Says::PageOrFrame) => {}
            Says::Alone(kind, space, Role::Definition) => {
                let Some(scope) = self.scope(space) else { return };
                // a name given here: the ones named in its namespace that nothing gives
                let index = self.index;
                let mut seen: Vec<&str> = Vec::new();
                for located in index.named_in(kind, &scope) {
                    let (p, s) = located;
                    if self.typed_here(&located)
                        || matches!(s.role, Role::Definition | Role::Words)
                        || seen.contains(&&*s.name)
                        || !index.resolve(s).is_empty()
                    {
                        continue;
                    }
                    seen.push(&s.name);
                    self.id(kind, (p, s), None);
                }
            }
            Says::Alone(kind, space, _) => {
                if let Some(scope) = self.scope(space) {
                    self.given(&kinds_of(kind), &scope);
                }
            }
            Says::NodeOrOpener => {
                self.given(&[Kind::Node], &folder());
                self.word("opener", "the node that opened the dialog (SPEC.md §4)");
            }
            Says::Guard | Says::Expression => self.expression(&folder()),
            // a nav's words: its catalog's keys are offered, and plain words are the person's own
            Says::KeyOrWords => self.given(&[Kind::CatalogKey], &folder()),
            Says::EntityField => self.entity_field(),
            Says::PageOrFrame => {
                if self.place.before.ends_with("frame:") {
                    self.given(&[Kind::Frame], &folder());
                } else {
                    self.given(&[Kind::Page], &folder());
                    let frames: Vec<String> = self
                        .index
                        .given_in(&[Kind::Frame], &folder())
                        .into_iter()
                        .map(|(_, s)| s.name.to_string())
                        .collect();
                    for f in frames {
                        let label = format!("frame:{f}");
                        self.items.push(Item {
                            insert: self.scalar_text(&label),
                            label,
                            what: What::Id(Kind::Frame),
                            detail: Some("frame: every page of the frame".to_string()),
                            documentation: None,
                            given: None,
                        });
                    }
                }
            }
        }
    }

    /// inside an expression (SPEC.md §3): a state in the quotes `state` is compared with, else a guard or a context
    /// variable
    fn expression(&mut self, folder: &Scope) {
        let before = self.place.before.as_str();
        match open_quote(before) {
            Some(q) if compares_state(&before[..q]) => self.given(&[Kind::State], folder),
            Some(_) => {}
            None => self.given(&[Kind::Guard, Kind::Variable], folder),
        }
    }

    /// a node's `holds`: an entity of the flow's domain, then one of its fields after the dot
    fn entity_field(&mut self) {
        let Some(domain) = self.scope(Space::Domain) else { return };
        let typed = self.place.typed.clone();
        match typed.split_once('.') {
            None => {
                let index = self.index;
                for (p, s) in index.given_in(&[Kind::Entity], &domain) {
                    self.id(Kind::Entity, (p, s), None);
                    if let Some(last) = self.items.last_mut() {
                        last.insert = format!("{}.", s.name);
                    }
                }
            }
            Some((entity, _)) => {
                let files: Vec<String> = self
                    .index
                    .given_in(&[Kind::Entity], &domain)
                    .into_iter()
                    .filter(|(_, s)| *s.name == *entity)
                    .map(|(p, _)| p.to_string())
                    .collect();
                let mut fields: Vec<(String, Option<String>)> = Vec::new();
                for f in files {
                    let Some(v) = self.t0.value(self.snap, &f) else { continue };
                    let Some(fs) = walk_keys(&v, &["entities", entity, "fields"]).and_then(Value::as_object) else {
                        continue;
                    };
                    for (name, schema) in fs.iter() {
                        if !fields.iter().any(|(n, _)| n == name) {
                            fields.push((name.clone(), schema.get_str("type").map(String::from)));
                        }
                    }
                }
                for (name, t) in fields {
                    let label = format!("{entity}.{name}");
                    self.items.push(Item {
                        insert: self.scalar_text(&label),
                        label,
                        what: What::Value,
                        detail: Some(t.map_or_else(|| "field".to_string(), |t| format!("field · {t}"))),
                        documentation: None,
                        given: None,
                    });
                }
            }
        }
    }

    /// a word of the format, offered as a value
    fn word(&mut self, label: &str, documentation: &str) {
        self.items.push(Item {
            label: label.to_string(),
            what: What::Value,
            detail: None,
            documentation: Some(documentation.to_string()),
            insert: self.scalar_text(label),
            given: None,
        });
    }

    /// a word on an id: a catalog key's words in the first locale that gives it
    /// a word on an id: a catalog key's words, in the catalog the file names (a ui's or a nav's `catalog:`) where it
    /// gives the key, else in the first locale that does
    fn detail_of(&mut self, kind: Kind, path: &str, name: &str) -> Option<String> {
        if kind != Kind::CatalogKey {
            return None;
        }
        let own = self.own_catalog();
        for catalog in own.iter().map(String::as_str).chain([path]) {
            let Some(value) = self.t0.value(self.snap, catalog) else { continue };
            let Some(words) = value.get(name).and_then(Value::as_str) else { continue };
            let locale = nodepath::basename(catalog);
            let locale = locale.strip_suffix(".json").unwrap_or(&locale).to_string();
            return Some(format!("{locale}: {}", short(words)));
        }
        None
    }

    /// the catalog the file names on its `catalog:` line, beside it, read from the text as it is (no YAML needed)
    fn own_catalog(&self) -> Option<String> {
        let text = self.snap.text(self.path)?;
        let line = text.lines().find_map(|l| l.strip_prefix("catalog:"))?;
        let rel = line.split(" #").next()?.trim().trim_matches(['\'', '"']);
        (!rel.is_empty()).then(|| key(&nodepath::join2(&nodepath::dirname(self.path), rel)))
    }

    /// a context variable's values where one is given it: its `initial` (`any`, or one of them) and an effect's `set`
    fn variable_values(&mut self) {
        if self.file != Some(FileKind::Flow) || !self.place.before.is_empty() {
            return;
        }
        let p: Vec<Option<&str>> = self
            .place
            .path
            .iter()
            .map(|s| match s {
                Step::Key(k) => Some(k.as_str()),
                Step::Item(_) => None,
            })
            .collect();
        let (variable, any) = match p.as_slice() {
            [Some("context"), Some(v), Some("initial")] => (v.to_string(), true),
            [Some("effects"), Some(_), Some("set"), Some(v)] => (v.to_string(), false),
            _ => return,
        };
        if any {
            self.word("any", "the checker starts from every value of the variable (SPEC.md §2)");
        }
        let held = self.place.data.get(2).and_then(Option::as_ref).filter(|_| any).cloned();
        let values = match held {
            Some(v) => v.get("values").cloned(),
            None => self
                .t0
                .value(self.snap, self.path)
                .and_then(|f| walk_keys(&f, &["context", &variable, "values"]).cloned()),
        };
        for v in values.as_ref().and_then(Value::as_array).into_iter().flatten() {
            let label = js::to_js_string(v);
            let insert = if v.is_string() { self.scalar_text(&label) } else { label.clone() };
            self.items.push(Item {
                label,
                what: What::Value,
                detail: Some(format!("a value of {variable}")),
                documentation: None,
                insert,
                given: None,
            });
        }
    }

    /// who takes a step (a flow's `by`, a state's, a transition's) and a policy's `actor`: the actors of the domain,
    /// which its `actors` gives (SPEC.md §5, Actors)
    fn actors(&mut self) {
        let Some(file) = self.file else { return };
        let p = &self.place.path;
        let by = |s: Option<&Step>| matches!(s, Some(Step::Key(k)) if k == "by");
        let at = match file {
            FileKind::Flow => {
                by(p.last())
                    && (p.len() == 1
                        || matches!(p.as_slice(), [Step::Key(s), _, Step::Key(_)] if s == "states")
                        || matches!(p.first(), Some(Step::Key(s)) if s == "states")
                            && p.iter().any(|x| *x == Step::Key("on".into())))
            }
            FileKind::Domain => {
                matches!(p.as_slice(), [Step::Key(a), Step::Item(_), Step::Key(b)] if a == "policies" && b == "actor")
            }
            _ => false,
        };
        if !at || !self.place.before.is_empty() {
            return;
        }
        let Some(scope) = self.scope(Space::Domain) else { return };
        let Some(folder) = self.index.domain_folder(&scope) else { return };
        let files: Vec<String> = self
            .index
            .all()
            .filter(|(f, s)| s.kind == Kind::Domain && s.role == Role::Definition && nodepath::dirname(f) == folder)
            .map(|(f, _)| f.to_string())
            .collect();
        let mut seen: Vec<String> = Vec::new();
        for f in files {
            let Some(v) = self.t0.value(self.snap, &f) else { continue };
            for (name, actor) in v.get_object("actors").into_iter().flat_map(|o| o.iter()) {
                if seen.contains(name) {
                    continue;
                }
                seen.push(name.clone());
                self.items.push(Item {
                    label: name.clone(),
                    what: What::Value,
                    detail: Some(format!("actor · in {}", nodepath::basename(&f))),
                    documentation: actor.get_str("title").or_else(|| actor.get_str("description")).map(String::from),
                    insert: self.scalar_text(name),
                    given: None,
                });
            }
        }
    }

    /// a nav's page title, which is a catalog key or plain words (nav.schema.json): the nav's catalog keys
    fn catalog_words(&mut self) {
        if self.file != Some(FileKind::Nav) {
            return;
        }
        let p = &self.place.path;
        let title = matches!(p.as_slice(), [Step::Key(a), Step::Key(_), Step::Key(t)] if a == "pages" && t == "title");
        if title && self.place.before.is_empty() {
            let folder = index::scope_at(self.path, FileKind::Nav, Space::Folder);
            self.given(&[Kind::CatalogKey], &folder);
        }
    }

    fn schema_keys(&mut self, held: &[schema::Held], item: bool) {
        let Some(kind) = self.kind else { return };
        let mut keys = schema::keys(kind, held);
        // the ones it requires first
        keys.sort_by_key(|k| !k.required);
        for k in keys {
            if self.place.siblings.contains(&k.name) {
                continue;
            }
            let block = !self.place.flow && !item && matches!(k.shape, Shape::Map | Shape::List);
            let insert = if self.place.colon {
                k.name.clone()
            } else if block {
                format!("{}:", k.name)
            } else {
                format!("{}: ", k.name)
            };
            let shape = match k.shape {
                Shape::Map => "a map",
                Shape::List => "a list",
                Shape::Scalar => "a value",
                Shape::Any => "a value, a list or a map",
            };
            let detail = if k.required { format!("key · {shape} · required") } else { format!("key · {shape}") };
            self.items.push(Item {
                label: k.name,
                what: What::Key,
                detail: Some(detail),
                documentation: k.description,
                insert,
                given: None,
            });
        }
    }

    fn schema_values(&mut self, held: &[schema::Held]) {
        let Some(kind) = self.kind else { return };
        if !self.place.before.is_empty() {
            return;
        }
        let role = matches!(self.place.path.last(), Some(Step::Key(k)) if k == "role")
            && schema::words(kind, held).is_some_and(|w| w.contains("WAI-ARIA"));
        let mut values = schema::values(kind, held);
        if role && values.is_empty() {
            // a binding's `role` is a string the schema does not list: the roles a ui's node may expose
            let ui = schema::at(SchemaKind::Ui, &role_path(), &[], &mut false);
            values = schema::values(SchemaKind::Ui, &ui);
        }
        for (v, words) in values {
            let label = js::to_js_string(&v);
            let insert = match &v {
                Value::String(s) => self.scalar_text(s),
                _ => label.clone(),
            };
            let (what, detail) =
                if role { (What::Role, Some(aria_category(&label).to_string())) } else { (What::Value, None) };
            self.items.push(Item { label, what, detail, documentation: words, insert, given: None });
        }
    }

    /// a scalar as it is written at the place: as it is inside quotes, else quoted where YAML would read it as another
    /// value or not as a plain scalar
    fn scalar_text(&self, s: &str) -> String {
        if self.place.quoted || plain_ok(s, self.place.flow) {
            s.to_string()
        } else {
            format!("'{}'", s.replace('\'', "''"))
        }
    }
}

/// the kinds a place that names one of `kind` may find given: a guard or a context variable for a name
fn kinds_of(kind: Kind) -> Vec<Kind> {
    match kind {
        Kind::Name | Kind::Guard | Kind::Variable => vec![Kind::Guard, Kind::Variable],
        k => vec![k],
    }
}

fn walk_keys<'v>(v: &'v Value, keys: &[&str]) -> Option<&'v Value> {
    keys.iter().try_fold(v, |v, k| v.get(k))
}

/// the path of a ui node's `role`
fn role_path() -> Vec<Step> {
    ["nodes", "n", "role"].iter().map(|k| Step::Key((*k).to_string())).collect()
}

/// the byte where a string literal the caret is in opens, in an expression's text before it
fn open_quote(before: &str) -> Option<usize> {
    let b = before.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\'' || b[i] == b'"' {
            match before[i + 1..].find(b[i] as char) {
                Some(e) => i += e + 2,
                None => return Some(i),
            }
        } else {
            i += 1;
        }
    }
    None
}

/// whether an expression's text before a string literal compares `state` with it: `state == `, `state != `,
/// `state in [`, `state not in [`, with literals and commas between the bracket and it
fn compares_state(src: &str) -> bool {
    let toks = index::lex(src);
    let name = |i: usize, w: &str| toks.get(i).is_some_and(|t| t.tok == Tok::Name && src[t.at.clone()] == *w);
    let mut j = toks.len();
    if j > 0 && toks[j - 1].tok == Tok::Op {
        j -= 1;
    } else {
        while j > 0 && matches!(toks[j - 1].tok, Tok::Str | Tok::Other) {
            j -= 1;
        }
        if j == 0 || toks[j - 1].tok != Tok::Open || src[toks[j - 1].at.clone()] != *"[" {
            return false;
        }
        j -= 1;
        if j == 0 || !name(j - 1, "in") {
            return false;
        }
        j -= 1;
    }
    if j > 0 && name(j - 1, "not") {
        j -= 1;
    }
    j > 0 && name(j - 1, "state")
}

/// whether a string is written as it is as a plain scalar and read back as that string
fn plain_ok(s: &str, flow: bool) -> bool {
    let Some(first) = s.chars().next() else { return false };
    // YAML 1.2's core schema, which the check's reader holds to: its booleans, nulls and numbers
    let reserved = matches!(s, "true" | "True" | "TRUE" | "false" | "False" | "FALSE" | "null" | "Null" | "NULL" | "~")
        || (s.parse::<f64>().is_ok() && (first.is_ascii_digit() || matches!(first, '-' | '+' | '.')))
        || s.starts_with("0x")
        || s.starts_with("0o")
        || matches!(s, ".inf" | ".Inf" | ".INF" | ".nan" | ".NaN" | ".NAN");
    !reserved
        && !"-?:,[]{}#&*!|>'\"%@`".contains(first)
        && !first.is_whitespace()
        && !s.ends_with([' ', ':'])
        && !s.contains(": ")
        && !s.contains(" #")
        && !(flow && s.contains([',', '[', ']', '{', '}']))
}

/// a catalog's words on one line, cut short
fn short(words: &str) -> String {
    let one: String = words.split_whitespace().collect::<Vec<_>>().join(" ");
    match one.char_indices().nth(60) {
        Some((i, _)) => format!("{}…", &one[..i]),
        None => one,
    }
}

/// the category of a WAI-ARIA 1.2 role (WAI-ARIA 1.2 §5.3, Categorization of Roles)
fn aria_category(role: &str) -> &'static str {
    match role {
        "button" | "checkbox" | "gridcell" | "link" | "menuitem" | "menuitemcheckbox" | "menuitemradio" | "option"
        | "progressbar" | "radio" | "scrollbar" | "searchbox" | "slider" | "spinbutton" | "switch" | "tab"
        | "tabpanel" | "textbox" | "treeitem" => "widget role",
        "combobox" | "grid" | "listbox" | "menu" | "menubar" | "radiogroup" | "tablist" | "tree" | "treegrid" => {
            "composite widget role"
        }
        "banner" | "complementary" | "contentinfo" | "form" | "main" | "navigation" | "region" | "search" => {
            "landmark role"
        }
        "alert" | "log" | "marquee" | "status" | "timer" => "live region role",
        "alertdialog" | "dialog" => "window role",
        _ => "document structure role",
    }
}

/// the items in the order they are offered: those whose label starts with what is typed (case aside), then those that
/// hold its letters in order; each label once
fn ranked(items: Vec<Item>, typed: &str) -> Vec<Item> {
    let typed: Vec<char> = typed.chars().flat_map(char::to_lowercase).collect();
    let mut seen = std::collections::HashSet::new();
    let mut scored: Vec<(u8, usize, Item)> = items
        .into_iter()
        .enumerate()
        .filter(|(_, it)| seen.insert(it.label.clone()))
        .filter_map(|(i, it)| {
            let label: Vec<char> = it.label.chars().flat_map(char::to_lowercase).collect();
            let rank = if label.starts_with(&typed) {
                0
            } else if subsequence(&typed, &label) {
                1
            } else {
                return None;
            };
            Some((rank, i, it))
        })
        .collect();
    scored.sort_by_key(|(rank, i, _)| (*rank, *i));
    scored.into_iter().map(|(_, _, it)| it).collect()
}

fn subsequence(needle: &[char], hay: &[char]) -> bool {
    let mut h = hay.iter();
    needle.iter().all(|c| h.any(|x| x == c))
}
