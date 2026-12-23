//! T0, the tier that runs on every key (the desktop editor's plan, §5.1): what a file says of itself, as `delurio
//! check` says it. For each graph file, its `schema` findings (the YAML and the file's kind's schema); for a flow's
//! folder, the `load` finding its flow.yaml, ui.yaml and catalog give (a state that is not there, a ui node naming an
//! unknown state, …) or its `format-newer`. Each is a finding the whole check gives too, at the same place, in the
//! same words: T0 tells less than T1 and T2, never other.
//!
//! It runs in a background task on a `Snapshot`, and keeps what it found between runs (`T0` is `Send`): a file whose
//! text did not change is not read again, and a file that did is read again only where it changed. A large file
//! is read in parts: its top-level keys, and the keys of a top-level value that is a block map (domain.yaml's
//! `actions`, a flow's `states`, a ui's `nodes`), each part parsed and validated alone and kept by its text. That is
//! exact only where the file's kind's schema checks a map's keys apart from their values
//! (`delurio_core::schemas::splits`) and where the parts read alone read as the whole does; T0 reads the whole file
//! wherever it cannot tell so: a part that is no YAML where the text around it decides what is wrong (a quote or a
//! bracket left open, a part after it T0 does not hold), two parts with one key, a document marker, a line at the
//! left edge that starts no key, and the rare finding about the keys themselves (which is kept, by the keys, until
//! they change). A part that is no YAML otherwise is read in a frame of the parts beside it, and says where the file
//! is first no YAML, as the whole check does: the key being typed, before its colon, costs no whole reading.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use delurio_core::check::{CheckResult, Level, load_place};
use delurio_core::error::At;
use delurio_core::graph;
use delurio_core::js::{Object, Value};
use delurio_core::nodepath;
use delurio_core::schemas::{self, FORMAT, SchemaKind};
use delurio_core::yaml;

use crate::diag::{Age, Diagnostic, Tier, Tokens};
use crate::index::{self, FileKind, Symbol};
use crate::pos::{LineIndex, Place};
use crate::workspace::{Snapshot, key};

/// how T0 read a file this time
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// its text was the one read before: nothing was read
    Unchanged,
    /// in parts: `parsed` of them read again, the others' kept
    Parts { parsed: usize, of: usize },
    /// whole, and why
    Whole(&'static str),
    /// not a graph file: no schema covers it
    NotGraph,
}

/// T0's findings of one file
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// absolute and normal
    pub path: String,
    /// its `schema` findings, in the order of their places
    pub schema: Vec<CheckResult>,
    pub read: Read,
}

/// T0's finding of a flow's folder: its `load` or its `format-newer`, if any, which may be placed in any of its files
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    /// the folder, absolute and normal
    pub dir: String,
    pub finding: Option<CheckResult>,
}

/// one part of a file read alone: its path of keys (one or two), its value, its findings with their lines counted
/// from the part's first, and its tokens in bytes from the part's first (to place a finding's end)
struct Part {
    text: Arc<str>,
    parent: Option<String>,
    key: String,
    value: Value,
    failures: Vec<(usize, usize, String, String)>,
    tokens: Tokens,
    /// the ids it gives and names (`index`), their bytes from the part's first
    symbols: Arc<[Symbol]>,
}

/// a finding about the keys (the frame), kept with the part it is placed in: its path, and its line from the part's
/// first, so that it moves with the part
struct Anchored {
    part: (Option<String>, String),
    line: usize,
    column: usize,
    said: String,
    pointer: String,
}

/// what T0 keeps of a file between runs
#[derive(Default)]
struct Known {
    text: Option<Arc<str>>,
    found: Option<Found>,
    parts: HashMap<u64, Part>,
    /// the keys' stub and their findings, placed
    frame: Option<(Value, Vec<Anchored>)>,
    /// the file's value, once read (for its folder's load)
    value: Option<Arc<Value>>,
    /// whether the text was read whole in parts, every part YAML, no key twice: then its value is its parts'
    in_parts: bool,
    /// the text is no YAML, as T0 found in one part: what `read_yaml` says of it (`T0::load` gives it for flow.yaml)
    broken: Option<Broken>,
    /// where each part is in the text, when it was read in parts (`in_parts`)
    layout: Layout,
    /// a text's tokens, when it was not read in parts: read whole with findings, or parsed once to place a finding
    /// in it (none of a text with a part that is no YAML: its findings are placed by the word)
    tokens: Option<(Arc<str>, Arc<Tokens>)>,
    /// a text's symbols, when it was not read in parts
    symbols: Option<(Arc<str>, Arc<[Symbol]>)>,
}

/// what `read_yaml` says of a text T0 found no YAML in one part: the part's first byte, and the refusal or the first
/// YAML error in the part's frame, with its offsets and its line moved into the whole text by `at` (`no_yaml`)
#[derive(Clone)]
struct Broken {
    start: usize,
    from: usize,
    line: usize,
    thrown: Thrown,
}

#[derive(Clone)]
enum Thrown {
    Refused(yaml::Unsupported),
    Issue(yaml::YamlIssue),
}

impl Broken {
    /// the error, for the whole text it was found in
    fn error(&self, text: &str) -> delurio_core::error::Error {
        let start = text[..self.start].encode_utf16().count();
        let at = |offset: usize| offset - self.from + start;
        match &self.thrown {
            Thrown::Refused(u) => {
                let u = yaml::Unsupported { offset: at(u.offset), line: self.line, ..u.clone() };
                yaml::refused(&u)
            }
            Thrown::Issue(e) => {
                let e = yaml::YamlIssue { pos: (at(e.pos.0), at(e.pos.1)), line_pos: None, ..e.clone() };
                yaml::thrown_in(text, e)
            }
        }
    }
}

/// T0's state: what it found, by file
#[derive(Default)]
pub struct T0 {
    files: HashMap<String, Known>,
}

impl T0 {
    pub fn new() -> T0 {
        T0::default()
    }

    /// what T0 kept of a file, dropped (it was closed and saved, or deleted)
    pub fn forget(&mut self, path: &str) {
        self.files.remove(&key(path));
    }

    /// the file's T0 findings, in the snapshot; read again only where its text changed since the last run
    pub fn file(&mut self, snap: &Snapshot, path: &str) -> Found {
        let path = key(path);
        let text = snap.text(&path);
        if let Some(known) = self.files.get(&path)
            && let (Some(t), Some(k), Some(found)) = (&text, &known.text, &known.found)
            && (Arc::ptr_eq(t, k) || t == k)
        {
            return Found { read: Read::Unchanged, ..found.clone() };
        }
        let beside = self.ids_beside(snap, &path);
        let known = self.files.entry(path.clone()).or_default();
        let found = snap.reading(|| check_file(&path, text.as_ref(), known, &beside));
        known.text = text;
        known.found = Some(found.clone());
        found
    }

    /// the graph files beside a file that a schema finding takes its graph's id from (`schemas::graph_id_beside`), in
    /// its order, each with its id when T0 holds the file's value as it is in the snapshot (None inside: it has none)
    fn ids_beside(&self, snap: &Snapshot, path: &str) -> Beside {
        let dir = nodepath::dirname(path);
        ["flow.yaml", "nav.yaml", "ui.yaml"]
            .into_iter()
            .map(|name| {
                let file = nodepath::join2(&dir, name);
                let id = self.files.get(&file).and_then(|known| {
                    let text = snap.text(&file)?;
                    let fresh = known.text.as_ref().is_some_and(|k| Arc::ptr_eq(k, &text) || *k == text);
                    if !fresh {
                        return None;
                    }
                    if let Some(v) = &known.value {
                        return Some(v.get_str("id").map(String::from));
                    }
                    (known.in_parts && known.found.is_some()).then(|| {
                        known
                            .parts
                            .values()
                            .find(|p| p.parent.is_none() && p.key == "id")?
                            .value
                            .as_str()
                            .map(String::from)
                    })
                });
                (file, id)
            })
            .collect()
    }

    /// the folder's T0 load: flow.yaml, ui.yaml and the catalog read as `delurio check` loads them, from the values T0
    /// holds of the files it read, and the files it has not read parsed once
    pub fn load(&mut self, snap: &Snapshot, dir: &str) -> Loaded {
        let dir = key(dir);
        let flow = nodepath::join2(&dir, "flow.yaml");
        let ui = nodepath::join2(&dir, "ui.yaml");
        let mut lent: Vec<(Arc<str>, Value)> = Vec::new();
        let mut newer: Option<String> = None;
        // flow.yaml is the first file a load reads: when it is no YAML, that is the load's error, read once here
        let mut flow_error: Option<delurio_core::error::Error> = None;
        for file in [&flow, &ui] {
            let Some(text) = snap.text(file) else { continue };
            let same =
                self.files.get(file).and_then(|k| k.text.as_ref()).is_some_and(|k| Arc::ptr_eq(k, &text) || *k == text);
            // a value T0 holds as it is, else one from the parts it read this text in, else the text parsed once
            let held = self.files.get(file).and_then(|k| k.value.clone()).filter(|_| same);
            // flow.yaml that T0 found no YAML in one part: what reading it would say, without reading it
            let broken = self.files.get(file).and_then(|k| k.broken.clone()).filter(|_| same && *file == flow);
            if let Some(broken) = broken {
                flow_error = Some(broken.error(&text));
                break;
            }
            let value = match held {
                Some(v) => Some(Value::clone(&v)),
                None => match value_of_parts(self, file).filter(|_| same) {
                    Some(v) => Some(v),
                    None => {
                        let read = match snap.reading(|| yaml::read_yaml(&text)) {
                            Ok(v) => Some(v),
                            Err(err) => {
                                if *file == flow {
                                    flow_error = Some(err);
                                    break;
                                }
                                None
                            }
                        };
                        let known = self.files.entry(file.clone()).or_default();
                        if !same {
                            // the value is of this text; its findings are not read yet
                            known.text = Some(text.clone());
                            known.found = None;
                            known.in_parts = false;
                            known.broken = None;
                        }
                        known.value = read.clone().map(Arc::new);
                        read
                    }
                },
            };
            if let Some(v) = value {
                if *file == flow {
                    newer = v.get_str("schema").filter(|s| *s != FORMAT).map(String::from);
                }
                lent.push((text, v));
            }
        }
        let finding = if let Some(newer) = newer {
            let message = format!("written in {newer}; this checker reads {FORMAT}: pin a version that reads it");
            let text = snap.text(&flow).unwrap_or_default();
            let at = text
                .split('\n')
                .enumerate()
                .find_map(|(i, l)| {
                    l.find("schema:").map(|c| At { line: i + 1, column: l[..c].encode_utf16().count() + 1 })
                })
                .unwrap_or(At { line: 1, column: 1 });
            Some(result("format-newer", &flow, at, message, &dir, "schema"))
        } else if snap.text(&flow).is_none() {
            None
        } else if let Some(err) = flow_error {
            let err = err.placed(delurio_core::error::ErrorPlace::file("flow.yaml"));
            let (file, at) = snap.reading(|| load_place(&dir, &flow, &err));
            Some(result("load", &file, at, err.first_line().to_string(), &dir, "load"))
        } else {
            snap.reading(|| {
                yaml::knowing(lent, || match graph::load(&dir) {
                    Ok(_) => None,
                    Err(err) => {
                        let (file, at) = load_place(&dir, &flow, &err);
                        Some(result("load", &file, at, err.first_line().to_string(), &dir, "load"))
                    }
                })
            })
        };
        Loaded { dir, finding }
    }

    /// the file's value in the snapshot, as delurio-core reads it (hover reads a name's from it): the one T0 holds of
    /// its text, else its parts' when T0 read the text in parts, else the text parsed once; kept with the text until
    /// it changes. None when the file is not there or is no YAML
    pub fn value(&mut self, snap: &Snapshot, path: &str) -> Option<Arc<Value>> {
        let path = key(path);
        let text = snap.text(&path)?;
        let same =
            self.files.get(&path).and_then(|k| k.text.as_ref()).is_some_and(|k| Arc::ptr_eq(k, &text) || *k == text);
        if same {
            if let Some(v) = self.files.get(&path).and_then(|k| k.value.clone()) {
                return Some(v);
            }
            if let Some(v) = value_of_parts(self, &path) {
                let v = Arc::new(v);
                self.files.entry(path).or_default().value = Some(v.clone());
                return Some(v);
            }
        }
        let read = Arc::new(snap.reading(|| yaml::read_yaml(&text)).ok()?);
        let known = self.files.entry(path).or_default();
        if !same {
            // the value is of this text; its findings are not read yet (as `load` keeps a value it read)
            known.text = Some(text);
            known.found = None;
            known.in_parts = false;
            known.broken = None;
        }
        known.value = Some(read.clone());
        Some(read)
    }

    /// how T0 read the file the last time it read it (`Found::read`); None when it holds nothing of it
    pub fn last_read(&self, path: &str) -> Option<Read> {
        self.files.get(&key(path))?.found.as_ref().map(|f| f.read.clone())
    }

    /// the file's T0 findings (`file`), each placed on its range: tier T0, of the snapshot
    pub fn diagnostics(&mut self, snap: &Snapshot, path: &str) -> Vec<Diagnostic> {
        let age = Age::of(snap);
        let found = self.file(snap, path);
        found.schema.into_iter().map(|f| self.place(snap, f, Tier::T0, age)).collect()
    }

    /// the ids the file gives and names in the snapshot (`index`), read with its findings (`file`): from the parts T0
    /// holds of it, each read again only when it changed; of a text with a part that is no YAML, every other part's;
    /// of a file read whole, the whole text's. Their bytes are in the snapshot's text
    pub fn symbols(&mut self, snap: &Snapshot, path: &str) -> Vec<Symbol> {
        let path = key(path);
        self.file(snap, &path);
        let Some(known) = self.files.get(&path) else { return Vec::new() };
        if !known.layout.is_empty() {
            let mut out = Vec::new();
            for &Held { start, hash, .. } in &known.layout {
                if let Some(part) = known.parts.get(&hash) {
                    out.extend(
                        part.symbols
                            .iter()
                            .map(|s| Symbol { bytes: s.bytes.start + start..s.bytes.end + start, ..s.clone() }),
                    );
                }
            }
            return out;
        }
        known.symbols.as_ref().map_or_else(Vec::new, |(_, s)| s.to_vec())
    }

    /// a finding placed on its range in its file's text in the snapshot, the one its check read: its end from the
    /// tokens of the part it is in when T0 holds the text in parts, else from the text's tokens, read once and kept
    /// with the text
    pub fn place(&mut self, snap: &Snapshot, finding: CheckResult, tier: Tier, age: Age) -> Diagnostic {
        let path = key(&finding.file);
        let Some(text) = snap.text(&path) else {
            return Diagnostic::new(finding, tier, age, "", &LineIndex::new(""), None);
        };
        let owned;
        let lines = match snap.document(&path) {
            Some(doc) if Arc::ptr_eq(&doc.text, &text) => &doc.lines,
            _ => {
                owned = LineIndex::new(&text);
                &owned
            }
        };
        let at = lines.place_offset(&text, Place::new(finding.line, finding.column));
        let tokens = self.tokens_at(&path, &text, at);
        Diagnostic::new(finding, tier, age, &text, lines, tokens.as_deref())
    }

    /// the tokens to find the end of the one at `at` in the file's text, in the text's bytes: the part's that holds
    /// `at`, when T0 holds the text in parts, else the text's
    fn tokens_at(&mut self, path: &str, text: &Arc<str>, at: usize) -> Option<Arc<Tokens>> {
        let fresh = |t: &Arc<str>| Arc::ptr_eq(t, text) || **t == **text;
        if let Some(known) = self.files.get(path) {
            if known.in_parts && known.found.is_some() && known.text.as_ref().is_some_and(fresh) {
                let i = known.layout.partition_point(|h| h.start <= at).checked_sub(1)?;
                let Held { start, hash, .. } = known.layout[i];
                let part = known.parts.get(&hash)?;
                return Some(Arc::new(part.tokens.moved(start)));
            }
            if let Some((t, tokens)) = &known.tokens
                && fresh(t)
            {
                return Some(tokens.clone());
            }
        }
        let tokens = Arc::new(Tokens::of_file(path, text)?);
        self.files.entry(path.to_string()).or_default().tokens = Some((text.clone(), tokens.clone()));
        Some(tokens)
    }
}

fn result(rule: &str, file: &str, at: At, message: String, graph: &str, element: &str) -> CheckResult {
    CheckResult {
        rule: rule.to_string(),
        level: Level::Error,
        file: file.to_string(),
        line: at.line,
        column: at.column,
        message,
        graph: graph.to_string(),
        element: element.to_string(),
        notes: Vec::new(),
        baseline_state: None,
    }
}

/// the graph files beside a file, each with its id when T0 holds it (`T0::ids_beside`)
type Beside = Vec<(String, Option<Option<String>>)>;

/// the id a schema finding of a file names when the file gives none: `schemas::graph_id_beside`'s, from the values T0
/// holds where it holds them; `broken` is the file itself when it is no YAML (that one gives no id)
fn graph_beside(beside: &Beside, broken: Option<&str>) -> Option<String> {
    for (file, id) in beside {
        if Some(file.as_str()) == broken || !delurio_core::sources::exists(file) {
            continue;
        }
        let id = match id {
            Some(id) => id.clone(),
            None => delurio_core::sources::read_text(file)
                .ok()
                .and_then(|text| yaml::read_yaml(&text).ok())
                .and_then(|v| v.get_str("id").map(String::from)),
        };
        if id.is_some() {
            return id;
        }
    }
    None
}

/// the file read again, inside the snapshot's `reading`
fn check_file(path: &str, text: Option<&Arc<str>>, known: &mut Known, beside: &Beside) -> Found {
    let done = |schema: Vec<CheckResult>, read: Read| Found { path: path.to_string(), schema, read };
    if let (Some(kind), Some(text)) = (schemas::schema_kind_of(path), text)
        && let Some((schema, read)) = in_one_part(path, kind, text, known, beside)
    {
        return done(schema, read);
    }
    // what T0 held of the text before is not of this one
    known.broken = None;
    known.in_parts = false;
    known.layout.clear();
    known.tokens = None;
    known.symbols = None;
    let Some(kind) = schemas::schema_kind_of(path) else {
        known.parts.clear();
        known.value = None;
        // a tutorial has no schema of its own, and names a flow's states, events and nodes
        if let (Some(text), Some(fk)) = (text, FileKind::of(path, None)) {
            let parsed = yaml::parse_document(text);
            known.symbols = Some((text.clone(), index::symbols_of(path, fk, &[], &parsed.doc, text).into()));
        }
        return done(Vec::new(), Read::NotGraph);
    };
    let Some(text) = text else {
        known.parts.clear();
        known.value = None;
        return done(Vec::new(), Read::Whole("not readable"));
    };
    let mut kept: HashMap<u64, Part> = HashMap::new();
    let read = in_parts(path, kind, text, known, &mut kept, beside);
    match read {
        Ok((schema, read, keep_old, layout)) => {
            // a text that is no YAML for now keeps the parts it no longer has, for when it is again; its findings are
            // placed by the word, not by a tree of it
            if keep_old {
                known.parts.extend(kept);
                known.tokens = Some((text.clone(), Arc::default()));
            } else {
                known.parts = kept;
            }
            known.layout = layout;
            known.in_parts = !keep_old;
            known.value = None;
            done(schema, read)
        }
        Err(why) => {
            known.parts.extend(kept);
            known.frame = None;
            known.value = None;
            // the text parsed once, for its findings and the tokens that place them
            let (mut found, tokens, symbols) = yaml::parsing_once(|| {
                let found: Vec<CheckResult> =
                    schemas::validate_file(path).into_iter().map(|f| schema_result(path, f)).collect();
                let tokens = (!found.is_empty()).then(|| Tokens::of(text));
                let symbols = FileKind::of(path, Some(kind)).map(|fk| {
                    let parsed = yaml::parse_document(text);
                    index::symbols_of(path, fk, &[], &parsed.doc, text)
                });
                (found, tokens, symbols)
            });
            known.tokens = tokens.map(|t| (text.clone(), Arc::new(t)));
            known.symbols = symbols.map(|s| (text.clone(), s.into()));
            found.sort_by_key(|f| (f.line, f.column));
            done(found, Read::Whole(why))
        }
    }
}

/// a schema finding as `delurio check` reports it
fn schema_result(path: &str, f: schemas::SchemaFinding) -> CheckResult {
    let graph = f.graph.unwrap_or_else(|| path.to_string());
    result("schema", path, At { line: f.line, column: f.column }, f.message, &graph, &f.element)
}

/// where a slice of a text starts in it, in bytes
pub(crate) fn offset_in(text: &str, slice: &str) -> usize {
    slice.as_ptr() as usize - text.as_ptr() as usize
}

/// a part of the text, before it is read: its text, its first line, the key above it
pub(crate) struct Piece<'t> {
    pub(crate) text: &'t str,
    line: usize,
    pub(crate) parent: Option<&'t str>,
    /// a split value's first lines (`actions:` and the comments before its first key)
    header: bool,
}

/// the lines of a text, each with its first line number and its text with its `\n`
fn lines(text: &str) -> impl Iterator<Item = (usize, usize, &str)> {
    let mut start = 0;
    let mut n = 0;
    std::iter::from_fn(move || {
        if start >= text.len() {
            return None;
        }
        let end = text[start..].find('\n').map_or(text.len(), |i| start + i + 1);
        n += 1;
        let line = (n, start, &text[start..end]);
        start = end;
        Some(line)
    })
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// a line with nothing to read: blank, or a comment
fn idle(line: &str) -> bool {
    let t = line.trim_start_matches([' ', '\t']).trim_end_matches(['\n', '\r']);
    t.is_empty() || t.starts_with('#')
}

/// a key with no value on its line, `actions:` or `actions: # …`: its key
fn bare_key(line: &str) -> Option<&str> {
    let t = line.trim_end_matches(['\n', '\r']);
    let (k, rest) = t.split_once(':')?;
    let rest = rest.trim_start_matches(' ');
    let plain = !k.is_empty()
        && !k.contains([' ', '"', '\'', '{', '[', '#', '&', '*', '!', '|', '>', '?', '%', '@', '`', ','])
        && !k.starts_with('-');
    (plain && (rest.is_empty() || (rest.starts_with('#') && t[k.len() + 1..].starts_with(' ')))).then_some(k)
}

/// the text cut into parts, or why not
pub(crate) fn pieces<'t>(kind: SchemaKind, text: &'t str) -> Result<Vec<Piece<'t>>, &'static str> {
    // the top-level keys: each line that starts with neither a space, a tab, a comment nor a line break
    let mut tops: Vec<(usize, usize)> = Vec::new(); // (line, byte)
    for (n, at, line) in lines(text) {
        let b = line.as_bytes()[0];
        if line.starts_with("---") || line.starts_with("...") || b == b'%' {
            return Err("a document marker or directive");
        }
        if !matches!(b, b' ' | b'\t' | b'#' | b'\r' | b'\n') {
            // a line at the left edge that cannot start a key (a list's item, a flow collection, …) is not a part's
            if b"-?:,[]{}|>!&*@`".contains(&b) {
                return Err("a line at the left edge that starts no key");
            }
            tops.push((n, at));
        } else if tops.is_empty() && !idle(line) {
            return Err("text before the first top-level key");
        }
    }
    if tops.is_empty() {
        return Err("no top-level key");
    }
    let mut out = Vec::new();
    // the comments before the first key go with it
    let mut starts: Vec<(usize, usize)> = tops.clone();
    starts[0] = (1, 0);
    for (i, &(line, at)) in starts.iter().enumerate() {
        let end = starts.get(i + 1).map_or(text.len(), |&(_, e)| e);
        let whole = &text[at..end];
        let key_at = tops[i].1 - at;
        match split_value(kind, whole, key_at) {
            Some(children) => {
                let first = children.first().map_or(whole.len(), |&(_, b)| b);
                out.push(Piece { text: &whole[..first], line, parent: None, header: true });
                let parent =
                    bare_key(whole[key_at..].split_inclusive('\n').next().unwrap_or_default()).unwrap_or_default();
                for (j, &(l, b)) in children.iter().enumerate() {
                    let e = children.get(j + 1).map_or(whole.len(), |&(_, e)| e);
                    out.push(Piece { text: &whole[b..e], line: line + l, parent: Some(parent), header: false });
                }
            }
            None => out.push(Piece { text: whole, line, parent: None, header: false }),
        }
    }
    Ok(out)
}

/// a top-level key's text, read in parts when its value is a block map its kind's schema `splits` at: the line (from
/// the part's first, 0-based) and byte offset of each of its keys
fn split_value(kind: SchemaKind, whole: &str, key_at: usize) -> Option<Vec<(usize, usize)>> {
    let head = whole[key_at..].split_inclusive('\n').next()?;
    let key = bare_key(head)?;
    if !schemas::splits(kind, Some(key)) {
        return None;
    }
    let mut width = None;
    let mut children = Vec::new();
    let skip = whole[..key_at].matches('\n').count() + 1;
    for (n, at, line) in lines(whole).skip(skip) {
        if idle(line) {
            continue;
        }
        let i = indent(line);
        let w = *width.get_or_insert(i);
        if i == 0 || i < w || line.as_bytes()[i..].first().is_some_and(|b| *b == b'\t') {
            return None;
        }
        if i == w {
            if line[i..].starts_with('-') || line[i..].starts_with("? ") {
                return None;
            }
            children.push((n - 1, at));
        }
    }
    (children.len() > 1).then_some(children)
}

fn hash_of(parent: Option<&str>, text: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    parent.hash(&mut h);
    text.hash(&mut h);
    h.finish()
}

/// why a part was not read
enum Bad {
    /// the whole file must be read
    Whole(&'static str),
    /// the part is no YAML, or holds what delurio does not read (`T0` asks `no_yaml` whether that is its own to say)
    NoYaml,
}

impl From<&'static str> for Bad {
    fn from(why: &'static str) -> Bad {
        Bad::Whole(why)
    }
}

/// a key at no graph's place: it stands for the keys before a part, so the part reads as it does in the whole file
const STUB: &str = "'\u{e000}': 0\n";

/// what stands before the part `k` in a frame: a key of its level, when one is before it in the file (and the header of
/// the value it is in, for a key of one), so its first line reads as in the middle of its map, not as the start of a
/// document
fn context(pieces: &[Piece], k: usize) -> Option<String> {
    let piece = &pieces[k];
    let mut out = String::new();
    if piece.parent.is_none() {
        if k > 0 {
            out.push_str(STUB);
        }
        return Some(out);
    }
    let h = (0..k).rev().find(|&j| pieces[j].header)?;
    if h > 0 {
        out.push_str(STUB);
    }
    out.push_str(pieces[h].text);
    if h + 1 < k {
        out.push_str(&" ".repeat(indent(piece.text)));
        out.push_str(STUB);
    }
    Some(out)
}

/// where the file is first no YAML, or first holds what delurio does not read, when that is in the part `i` (no YAML
/// itself) and its own to say: the line (from the part's first), the column, the words as `validate_file` gives them,
/// and the key the part's first line gives. The part is read in a frame: the part before it as it is (in its own
/// `context`), and the part after it. The first place must lie in the part, all of what it says of, and every part
/// after it must be YAML as T0 holds it: then the whole file's reading says the same, and nothing earlier (the parts
/// before it are YAML). Else why not.
fn no_yaml(
    text: &str,
    pieces: &[Piece],
    i: usize,
    known: &Known,
) -> Result<(usize, usize, String, String, Option<Broken>), &'static str> {
    let piece = &pieces[i];
    let held = |p: &Piece| known.parts.get(&hash_of(p.parent, p.text)).is_some_and(|k| *k.text == *p.text);
    if !pieces[i + 1..].iter().all(held) {
        return Err("a part that is no YAML, and a part after it that T0 does not hold");
    }
    let prefix = match i.checked_sub(1) {
        Some(before) => {
            let mut c = context(pieces, before).ok_or("a key of a value read in parts with no header")?;
            c.push_str(pieces[before].text);
            c
        }
        None => String::new(),
    };
    let suffix = pieces.get(i + 1).map_or("", |p| p.text);
    let local = format!("{prefix}{}{suffix}", piece.text);
    let refused = yaml::unsupported(&local);
    let parsed = yaml::parse_document(&local);
    let first = parsed.doc.errors.first();
    // the part's own text, in UTF-16 units of `local`: from its first line to the end of its last line that is neither
    // blank nor a comment; and where its key starts, on its first line that is neither
    let from = prefix.encode_utf16().count();
    let (mut to, mut key_at) = (from, None);
    let mut at = from;
    for line in piece.text.split_inclusive('\n') {
        if !idle(line) {
            to = at + line.trim_end_matches(['\n', '\r']).encode_utf16().count();
            key_at = key_at.or(Some(at + indent(line)));
        }
        at += line.encode_utf16().count();
    }
    let (offset, until, place, said) = match (&refused, first) {
        (Some(u), e) if e.is_none_or(|e| u.offset < e.pos.0) => {
            (u.offset, u.offset, At { line: u.line, column: u.column }, u.message.clone())
        }
        (_, Some(e)) => {
            let said = format!("not YAML: {}", e.message.split('\n').next().unwrap_or(""));
            (e.pos.0, e.pos.1.max(e.pos.0), parsed.line_pos(e.pos.0), said)
        }
        _ => return Err("a part that is no YAML is YAML in its frame"),
    };
    if offset < from || offset >= to || until > to {
        return Err("a part that is no YAML where its frame decides");
    }
    // the key at the part's first line, as the frame's maps read it
    let key_at = key_at.ok_or("a part that is no YAML names no key")?;
    let mut maps: Vec<&yaml::Node> = parsed.doc.contents.iter().collect();
    let mut key = None;
    while let Some(node) = maps.pop() {
        let yaml::Node::Map(m) = node else { continue };
        for pair in &m.items {
            match pair.key.as_ref() {
                Some(k) if k.range()[0] == key_at => key = Some(pair.key_string()),
                _ => maps.extend(pair.value.as_ref()),
            }
        }
    }
    let key = key.ok_or("a part that is no YAML names no key")?;
    let lines_before = prefix.matches('\n').count();
    let line = place.line.max(1) - 1 - lines_before;
    // what `read_yaml` says: what delurio does not read, wherever it is, before any YAML error; when that is not in the
    // part, it is not T0's to say
    let start = offset_in(text, piece.text);
    let thrown = match (refused, first) {
        (Some(u), _) if (from..to).contains(&u.offset) => {
            let line = piece.line + u.line.max(1) - 1 - lines_before;
            Some(Broken { start, from, line, thrown: Thrown::Refused(u) })
        }
        (Some(_), _) => None,
        (None, Some(e)) => Some(Broken { start, from, line: 0, thrown: Thrown::Issue(e.clone()) }),
        (None, None) => None,
    };
    Ok((line, place.column, said, key, thrown))
}

/// one part read alone: its one key and value, and its failures; why not, when it does not read as one key
fn read_part(path: &str, kind: SchemaKind, piece: &Piece, parts_of: &[&str]) -> Result<Part, Bad> {
    let parsed = yaml::parse_document(piece.text);
    if !parsed.doc.errors.is_empty() || yaml::unsupported(piece.text).is_some() {
        return Err(Bad::NoYaml);
    }
    let Value::Object(map) = parsed.doc.to_js() else { return Err("a part is not one key".into()) };
    if map.len() != 1 {
        return Err("a part is not one key".into());
    }
    let Some((key, value)) = map.into_iter().next() else { return Err("a part is not one key".into()) };
    if piece.header && !value.is_null() {
        return Err("a split value's first line holds a value".into());
    }
    let failures = if piece.header {
        Vec::new()
    } else {
        let mut path: Vec<&str> = parts_of.to_vec();
        path.push(&key);
        schemas::part_failures(kind, &path, &value, &parsed.doc)
            .into_iter()
            .map(|(offset, said, pointer)| {
                let at = parsed.line_pos(offset.unwrap_or(0));
                (at.line.max(1) - 1, at.column, said, pointer)
            })
            .collect()
    };
    let tokens = Tokens::of_document(piece.text, &parsed.doc);
    let symbols = match FileKind::of(path, Some(kind)) {
        Some(fk) => index::symbols_of(path, fk, parts_of, &parsed.doc, piece.text).into(),
        None => Arc::default(),
    };
    Ok(Part { text: piece.text.into(), parent: piece.parent.map(String::from), key, value, failures, tokens, symbols })
}

/// where a part is in the text: its first byte, its first line, its hash (`hash_of`), and whether it opens a value read
/// in parts
#[derive(Clone, Copy)]
struct Held {
    start: usize,
    line: usize,
    hash: u64,
    header: bool,
}

/// where each part is, in the text's order
type Layout = Vec<Held>;

/// how many bytes two texts share at their start, and how many of the rest at their end
fn shared(a: &[u8], b: &[u8]) -> (usize, usize) {
    // by blocks, then by bytes: on every key, over the whole file
    const BLOCK: usize = 64;
    let same = a.as_chunks::<BLOCK>().0.iter().zip(b.as_chunks::<BLOCK>().0).take_while(|(x, y)| x == y);
    let blocks = same.count() * BLOCK;
    let head = blocks + a[blocks..].iter().zip(&b[blocks..]).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[head..], &b[head..]);
    let ends = a.as_rchunks::<BLOCK>().1.iter().rev().zip(b.as_rchunks::<BLOCK>().1.iter().rev());
    let blocks = ends.take_while(|(x, y)| x == y).count() * BLOCK;
    let (a, b) = (&a[..a.len() - blocks], &b[..b.len() - blocks]);
    (head, blocks + a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count())
}

/// whether a text put in the place of a key of a value read in parts, whose keys stand `width` in, is one key there:
/// the text around it is then cut as it was (`split_value`)
fn one_key(text: &str, width: usize) -> bool {
    lines(text).all(|(n, _, line)| {
        let i = indent(line);
        let first = line.as_bytes().get(i).copied();
        if n == 1 {
            return !idle(line) && i == width && !matches!(first, Some(b'-' | b'\t')) && !line[i..].starts_with("? ");
        }
        idle(line) || (i > width && first != Some(b'\t'))
    })
}

/// the file's schema findings when its text changed in one part alone, which is still one part, of the key it had: the
/// other parts are the ones T0 holds, where they were or moved, and the keys (the frame) are the same and had no
/// finding. That is a key typed into a value, and costs its part, not the file. None, with nothing changed, wherever it
/// cannot tell so: then the text is cut again (`in_parts`)
fn in_one_part(
    path: &str,
    kind: SchemaKind,
    text: &str,
    known: &mut Known,
    beside: &Beside,
) -> Option<(Vec<CheckResult>, Read)> {
    if !known.in_parts || known.found.is_none() || known.frame.is_some() {
        return None;
    }
    let before = known.text.clone()?;
    let (head, tail) = shared(before.as_bytes(), text.as_bytes());
    let i = known.layout.partition_point(|h| h.start <= head).checked_sub(1)?;
    let at = known.layout[i];
    let last = i + 1 == known.layout.len();
    let end = known.layout.get(i + 1).map_or(before.len(), |h| h.start);
    if at.header || before.len() - tail > end {
        return None;
    }
    let new_end = end + text.len() - before.len();
    let (was, now) = (&before[at.start..end], text.get(at.start..new_end)?);
    let old = known.parts.get(&at.hash)?;
    let still_one = (last || now.ends_with('\n'))
        && match &old.parent {
            Some(_) => one_key(now, indent(was)),
            None => {
                // the first part holds the comments above its key; any other starts with its key
                (i == 0 || !matches!(now.as_bytes().first(), None | Some(b' ' | b'\t' | b'#' | b'\r' | b'\n')))
                    && matches!(pieces(kind, now).as_deref(), Ok([one]) if !one.header)
            }
        };
    if !still_one {
        return None;
    }
    let hash = hash_of(old.parent.as_deref(), now);
    if known.parts.contains_key(&hash) {
        return None;
    }
    let piece = Piece { text: now, line: at.line, parent: old.parent.as_deref(), header: false };
    let parents: Vec<&str> = piece.parent.into_iter().collect();
    let part = read_part(path, kind, &piece, &parents).ok()?;
    // another key is another frame, and a file of another format has none
    if part.key != old.key || (part.parent.is_none() && part.key == "schema" && part.value != old.value) {
        return None;
    }
    let newlines = |t: &str| t.bytes().filter(|b| *b == b'\n').count();
    let (lines_before, lines_now) = (newlines(was), newlines(now));
    known.parts.remove(&at.hash);
    known.parts.insert(hash, part);
    known.layout[i].hash = hash;
    for h in &mut known.layout[i + 1..] {
        h.start = h.start - end + new_end;
        h.line = h.line - lines_before + lines_now;
    }
    known.value = None;
    known.tokens = None;
    known.symbols = None;
    known.broken = None;
    let parts: Vec<(usize, &Part)> = known.layout.iter().map(|h| (h.line, &known.parts[&h.hash])).collect();
    let schema = if of_another_format(&parts) { Vec::new() } else { findings(path, &parts, Vec::new(), beside) };
    Some((schema, Read::Parts { parsed: 1, of: parts.len() }))
}

/// the value of a top-level key read as one part, of the parts with their first lines
fn top<'p>(parts: &[(usize, &'p Part)], key: &str) -> Option<&'p Value> {
    parts.iter().find(|(_, p)| p.parent.is_none() && p.key == key).map(|(_, p)| &p.value)
}

/// a file written for another format is left to the format check
fn of_another_format(parts: &[(usize, &Part)]) -> bool {
    top(parts, "schema").and_then(Value::as_str).is_some_and(|s| s != FORMAT)
}

/// a file's findings, in the order of their places: those about its keys (`frame`) and those of each part, given with
/// its first line
fn findings(
    path: &str,
    parts: &[(usize, &Part)],
    frame: Vec<(usize, usize, String, String)>,
    beside: &Beside,
) -> Vec<CheckResult> {
    let mut failures = frame;
    for (first, part) in parts {
        for (line, column, said, pointer) in &part.failures {
            failures.push((first + line, *column, said.clone(), pointer.clone()));
        }
    }
    let mut out: Vec<CheckResult> = Vec::new();
    if failures.is_empty() {
        return out;
    }
    let own_file = nodepath::basename(path);
    let graph = top(parts, "id")
        .and_then(|v| v.as_str().map(String::from))
        .or_else(|| graph_beside(beside, None))
        .unwrap_or_else(|| path.to_string());
    for (line, column, said, pointer) in failures {
        if out.iter().any(|r| r.line == line && r.column == column && r.message == said) {
            continue;
        }
        let at = At { line, column };
        out.push(result("schema", path, at, said, &graph, &format!("{own_file}#{pointer}")));
    }
    out.sort_by_key(|f| (f.line, f.column));
    out
}

/// the file's schema findings from its parts, each read again only when its text changed: the findings, how it was
/// read, whether the parts T0 held before are to be kept beside the ones read now (the text is no YAML for now), and
/// where the parts are
fn in_parts(
    path: &str,
    kind: SchemaKind,
    text: &str,
    known: &mut Known,
    kept: &mut HashMap<u64, Part>,
    beside: &Beside,
) -> Result<(Vec<CheckResult>, Read, bool, Layout), &'static str> {
    if !schemas::splits(kind, None) {
        return Err("its kind's schema does not check its keys apart");
    }
    let pieces = pieces(kind, text)?;
    let layout: Layout = pieces
        .iter()
        .map(|p| Held {
            start: offset_in(text, p.text),
            line: p.line,
            hash: hash_of(p.parent, p.text),
            header: p.header,
        })
        .collect();
    // each part's hash, first line, and whether it opens a value read in parts
    let mut order: Vec<(u64, usize, bool)> = Vec::with_capacity(pieces.len());
    let mut parsed = 0;
    // the parts read again this time, by their path of keys
    let mut read_again: Vec<(Option<String>, String)> = Vec::new();
    for (piece, &Held { hash: h, .. }) in pieces.iter().zip(&layout) {
        if kept.contains_key(&h) {
            return Err("two parts with one text");
        }
        let part = match known.parts.remove(&h) {
            Some(p) if *p.text == *piece.text && p.parent.as_deref() == piece.parent => p,
            other => {
                if let Some(p) = other {
                    known.parts.insert(h, p);
                }
                parsed += 1;
                let parents: Vec<&str> = piece.parent.into_iter().collect();
                match read_part(path, kind, piece, &parents) {
                    Ok(part) => {
                        read_again.push((part.parent.clone(), part.key.clone()));
                        part
                    }
                    Err(Bad::Whole(why)) => return Err(why),
                    Err(Bad::NoYaml) => {
                        // the first place the file is no YAML, when no key before it is given twice: what
                        // `validate_file` says, and all it says
                        let i = order.len();
                        let (line, column, said, key, broken) = no_yaml(text, &pieces, i, known)?;
                        let siblings =
                            order.iter().map(|(h, _, _)| &kept[h]).filter(|p| p.parent.as_deref() == piece.parent);
                        let mut names: Vec<&str> = siblings.map(|p| p.key.as_str()).collect();
                        names.push(&key);
                        let tops: Vec<&str> = order
                            .iter()
                            .map(|(h, _, _)| &kept[h])
                            .filter(|p| p.parent.is_none())
                            .map(|p| p.key.as_str())
                            .collect();
                        if twice(&names) || twice(&tops) || twice_within(&order, kept) {
                            return Err("a key given twice before a part that is no YAML");
                        }
                        let graph = graph_beside(beside, Some(path)).unwrap_or_else(|| path.to_string());
                        let own_file = nodepath::basename(path);
                        let at = At { line: piece.line + line, column };
                        let found = result("schema", path, at, said, &graph, &format!("{own_file}#"));
                        known.broken = broken;
                        return Ok((vec![found], Read::Parts { parsed, of: pieces.len() }, true, layout));
                    }
                }
            }
        };
        kept.insert(h, part);
        order.push((h, piece.line, piece.header));
    }
    // the frame: the top-level keys, and the keys of the values read in parts, each value left out
    let mut stub = Object::new();
    let mut is_part: Vec<String> = Vec::new();
    let mut current: Option<(String, Object)> = None;
    let mut seen_top: Vec<&str> = Vec::new();
    for (h, _, header) in &order {
        let p = &kept[h];
        match &p.parent {
            None => {
                if let Some((k, o)) = current.take() {
                    stub.insert(k, Value::Object(o));
                }
                if seen_top.contains(&p.key.as_str()) {
                    return Err("a top-level key given twice");
                }
                seen_top.push(&p.key);
                // a header's key opens a value read in parts; another key is a part
                if *header {
                    current = Some((p.key.clone(), Object::new()));
                } else {
                    stub.insert(p.key.clone(), Value::Null);
                    is_part.push(pointer(&[&p.key]));
                }
            }
            Some(parent) => {
                let Some((k, o)) = current.as_mut().filter(|(k, _)| k == parent) else {
                    return Err("a part outside its value");
                };
                if o.contains_key(&p.key) {
                    return Err("a key given twice");
                }
                o.insert(p.key.clone(), Value::Null);
                is_part.push(pointer(&[k, &p.key]));
            }
        }
    }
    if let Some((k, o)) = current.take() {
        stub.insert(k, Value::Object(o));
    }
    let stub = Value::Object(stub);
    let parts: Vec<(usize, &Part)> = order.iter().map(|&(h, line, _)| (line, &kept[&h])).collect();
    if of_another_format(&parts) {
        return Ok((Vec::new(), Read::Parts { parsed, of: order.len() }, false, layout));
    }
    let part_line = |part: &(Option<String>, String)| {
        order.iter().find(|(h, _, _)| kept[h].parent == part.0 && kept[h].key == part.1).map(|&(_, line, _)| line)
    };
    let is_part_fn = |p: &str| is_part.iter().any(|x| x == p);
    let mut frame: Vec<(usize, usize, String, String)> = Vec::new();
    if !schemas::frame_failures(kind, &stub, &is_part_fn, None).is_empty() {
        // a finding's place is a node in the part it is in (the first key of a map, a key): it moves with the part,
        // and is found again when the part's text changes
        let same = known
            .frame
            .as_ref()
            .is_some_and(|(s, anchored)| *s == stub && anchored.iter().all(|a| !read_again.contains(&a.part)));
        if !same {
            // placed in the whole text, then kept by the part each is in, until the keys or that part change
            let whole = yaml::parse_document(text);
            let mut anchored = Vec::new();
            for (offset, said, pointer) in schemas::frame_failures(kind, &stub, &is_part_fn, Some(&whole.doc)) {
                let at = whole.line_pos(offset.unwrap_or(0));
                let line = at.line.max(1);
                let Some(&(h, first, _)) = order.iter().rev().find(|(_, first, _)| *first <= line) else {
                    return Err("a finding about the keys outside every part");
                };
                let p = &kept[&h];
                let part = (p.parent.clone(), p.key.clone());
                anchored.push(Anchored { part, line: line - first, column: at.column, said, pointer });
            }
            known.frame = Some((stub.clone(), anchored));
        }
        for a in known.frame.as_ref().map_or(&[][..], |(_, a)| a.as_slice()) {
            let Some(first) = part_line(&a.part) else { return Err("a finding about the keys outside every part") };
            frame.push((first + a.line, a.column, a.said.clone(), a.pointer.clone()));
        }
    } else {
        known.frame = None;
    }
    let read = Read::Parts { parsed, of: order.len() };
    Ok((findings(path, &parts, frame, beside), read, false, layout))
}

/// whether a name is given twice
fn twice(names: &[&str]) -> bool {
    names.iter().enumerate().any(|(i, n)| names[..i].contains(n))
}

/// whether a key is given twice inside one of the values read in parts so far
fn twice_within(order: &[(u64, usize, bool)], kept: &HashMap<u64, Part>) -> bool {
    let mut parents: Vec<&str> = order.iter().filter_map(|(h, _, _)| kept[h].parent.as_deref()).collect();
    parents.dedup();
    parents.iter().any(|parent| {
        let names: Vec<&str> = order
            .iter()
            .map(|(h, _, _)| &kept[h])
            .filter(|p| p.parent.as_deref() == Some(*parent))
            .map(|p| p.key.as_str())
            .collect();
        twice(&names)
    })
}

/// the JSON pointer of a path of keys, as Ajv writes an instance path
fn pointer(path: &[&str]) -> String {
    path.iter().map(|s| format!("/{}", s.replace('~', "~0").replace('/', "~1"))).collect()
}

/// the file's value from its parts, for its folder's load: None when it was not read in parts this time
pub fn value_of_parts(t0: &T0, path: &str) -> Option<Value> {
    let known = t0.files.get(&key(path)).filter(|k| k.in_parts && k.found.is_some())?;
    let text = known.text.as_deref()?;
    let kind = schemas::schema_kind_of(path)?;
    let pieces = pieces(kind, text).ok()?;
    let mut root = Object::new();
    let mut current: Option<(String, Object)> = None;
    for piece in &pieces {
        let part = known.parts.get(&hash_of(piece.parent, piece.text)).filter(|p| *p.text == *piece.text)?;
        match &part.parent {
            None => {
                if let Some((k, o)) = current.take() {
                    root.insert(k, Value::Object(o));
                }
                if piece.header {
                    current = Some((part.key.clone(), Object::new()));
                } else {
                    root.insert(part.key.clone(), part.value.clone());
                }
            }
            Some(_) => current.as_mut()?.1.insert(part.key.clone(), part.value.clone()),
        }
    }
    if let Some((k, o)) = current.take() {
        root.insert(k, Value::Object(o));
    }
    Some(Value::Object(root))
}
