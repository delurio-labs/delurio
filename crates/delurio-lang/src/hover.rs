//! What a name is, said where the person points at it (the desktop editor's plan, §5.1: "hover: what a name is, its
//! title and `say`, and for a domain action its policy and refusals"), as Markdown for the editor to show.
//!
//! The name is the symbol index's (`index`), and what is said of it is read from where it is given, in the snapshot's
//! text: a state's title and description, how it is left and what it runs; an event's transitions in each state that
//! handles it, with their `say`; a guard's expression; a context variable's values and their `say`; a node's type,
//! role and words; a catalog key's words in each locale; a domain action's route, who may do it (each policy whose
//! `do` lists it, in whichever of the domain's files) and its refusals; an entity's fields; an invariant's rule; a
//! page's and a frame's title; a flow's and a domain's title and summary. A name given nowhere says so. The graph's own
//! words are shown as they are written, in its language.

use std::fmt::Write as _;
use std::ops::Range as Span;
use std::sync::Arc;

use delurio_core::js::Value;
use delurio_core::nodepath;

use crate::index::{Index, Kind, Located, Role, Scope, Symbol};
use crate::t0::T0;
use crate::workspace::{Snapshot, key};

/// what is said of the name at a place: Markdown, and the bytes of the name it is said of
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hover {
    pub markdown: String,
    pub bytes: Span<usize>,
}

/// how many fields of an entity, or values of a variable, are listed before the rest are counted
const LISTED: usize = 12;

/// what the name at a byte offset of a file is (`Index::at`), read where it is given (`Index::resolve`); None where no
/// name is
pub fn hover(index: &Index, t0: &mut T0, snap: &Snapshot, path: &str, offset: usize) -> Option<Hover> {
    let path = key(path);
    let at = index.at(&path, offset)?;
    let given = index.resolve(at);
    let mut out = String::new();
    // a name an expression reads is the guard's or the variable's it resolves to
    let kind = match (at.kind, given.first()) {
        (Kind::Name, Some((_, s))) => s.kind,
        (k, _) => k,
    };
    let _ = write!(out, "**{}** `{}`", kind_words(kind), at.name);
    if let Some(of) = given.first().and_then(|g| owner(index, t0, snap, *g)) {
        let _ = write!(out, " · {of}");
    }
    if at.role == Role::Expression {
        out.push_str(" · read by an expression here");
    }
    out.push('\n');
    if given.is_empty() {
        let _ = write!(out, "\nGiven nowhere {}.\n", nowhere(at));
        return Some(Hover { markdown: out, bytes: at.bytes.clone() });
    }
    let values: Vec<(String, Arc<Value>)> = {
        let mut files: Vec<&str> = given.iter().map(|(p, _)| *p).collect();
        files.dedup();
        files.into_iter().filter_map(|p| Some((p.to_string(), t0.value(snap, p)?))).collect()
    };
    let name = &*at.name;
    let body = match kind {
        Kind::State => state(&values, name),
        Kind::Event => event(&values, name),
        Kind::Guard => guard(&values, name),
        Kind::Variable => variable(&values, name),
        Kind::Effect => effect(&values, name),
        Kind::Node => node(index, t0, snap, &values, name, &given),
        Kind::CatalogKey => catalog_key(&values, name),
        Kind::Action => action(index, t0, snap, &values, name, &given),
        Kind::Entity => entity(&values, name),
        Kind::Invariant => invariant(&values, name),
        Kind::Page => page(&values, name),
        Kind::Frame => titled(&merged(&values, &["frames", name])),
        Kind::Flow | Kind::Domain | Kind::Nav => graph(&values),
        Kind::Name => String::new(),
    };
    if !body.is_empty() {
        out.push('\n');
        out.push_str(&body);
    }
    // where it is given, when it is in another file than the one pointed at
    let elsewhere: Vec<&str> = {
        let mut files: Vec<&str> = given.iter().map(|(p, _)| *p).filter(|p| *p != path).collect();
        files.dedup();
        files
    };
    let mut out = out.trim_end().to_string();
    out.push('\n');
    if !elsewhere.is_empty() {
        let shown: Vec<String> = elsewhere.iter().map(|p| format!("`{}`", relative(snap, p))).collect();
        let _ = write!(out, "\nGiven in {}.\n", shown.join(", "));
    }
    Some(Hover { markdown: out, bytes: at.bytes.clone() })
}

fn kind_words(kind: Kind) -> &'static str {
    match kind {
        Kind::Name => "guard or context variable",
        Kind::Variable => "context variable",
        k => k.as_str(),
    }
}

/// where a name given nowhere was looked for
fn nowhere(at: &Symbol) -> &'static str {
    match (&at.scope, at.kind) {
        (Scope::Workspace, _) => "in the workspace",
        (Scope::DomainOf(_), _) => "in the domain the flow names (or the flow names none)",
        (Scope::DomainIn(_), _) => "in this domain",
        (_, Kind::Page | Kind::Frame) => "in this nav",
        (_, Kind::CatalogKey) => "in this flow's catalogs",
        (_, Kind::Name) => "as a guard or a context variable of this flow",
        _ => "in this flow",
    }
}

/// the path of a file from the workspace's root
fn relative(snap: &Snapshot, path: &str) -> String {
    let root = snap.root();
    path.strip_prefix(root).and_then(|p| p.strip_prefix('/')).unwrap_or(path).to_string()
}

/// the graph a definition is of: "flow `id`", "nav `id`", "domain `id`"
fn owner(index: &Index, t0: &mut T0, snap: &Snapshot, (path, s): Located) -> Option<String> {
    let id_of = |t0: &mut T0, file: &str| t0.value(snap, file).and_then(|v| v.get_str("id").map(String::from));
    match (&s.scope, s.kind) {
        (Scope::Workspace, _) => None,
        (Scope::DomainIn(_) | Scope::DomainOf(_), _) => id_of(t0, path).map(|id| format!("domain `{id}`")),
        (Scope::Bound(_), _) => None,
        (Scope::Folder(dir), Kind::Page | Kind::Frame) => {
            id_of(t0, &nodepath::join2(dir, "nav.yaml")).map(|id| format!("nav `{id}`"))
        }
        (Scope::Folder(dir), _) => {
            let flow = nodepath::join2(dir, "flow.yaml");
            index
                .file(&flow)
                .iter()
                .find(|s| s.kind == Kind::Flow && s.role == Role::Definition)
                .map(|s| format!("flow `{}`", s.name))
        }
    }
}

/// a value at a path of keys in each file, the first file's keys first: an action or an entity of a split domain is
/// written of in several files, and its maps merge key by key (SPEC.md §5)
fn merged(values: &[(String, Arc<Value>)], keys: &[&str]) -> Option<Value> {
    let mut out: Option<Value> = None;
    for (_, v) in values {
        let Some(found) = keys.iter().try_fold(&**v, |v, k| v.get(k)) else { continue };
        out = Some(match (out, found) {
            (None, f) => f.clone(),
            (Some(Value::Object(mut a)), Value::Object(b)) => {
                for (k, v) in b.iter() {
                    match (a.get_mut(k), v) {
                        (Some(Value::Object(inner)), Value::Object(more)) => {
                            for (k2, v2) in more.iter() {
                                if !inner.contains_key(k2) {
                                    inner.insert(k2.clone(), v2.clone());
                                }
                            }
                        }
                        (Some(_), _) => {}
                        (None, v) => a.insert(k.clone(), v.clone()),
                    }
                }
                Value::Object(a)
            }
            (Some(a), _) => a,
        });
    }
    out
}

/// a scalar as it is written: a string as it is, a number or a boolean as JavaScript writes it; a list of them joined
fn words(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(_) | Value::Bool(_) => Some(v.to_js_string()),
        Value::Array(items) => {
            let all: Vec<String> = items.iter().filter_map(words).collect();
            (!all.is_empty()).then(|| all.join(", "))
        }
        _ => None,
    }
}

/// a list of names as code: `a`, `b`
fn codes(v: &Value) -> Option<String> {
    let names: Vec<String> = match v {
        Value::Array(items) => items.iter().filter_map(words).map(|s| format!("`{s}`")).collect(),
        other => words(other).map(|s| vec![format!("`{s}`")]).unwrap_or_default(),
    };
    (!names.is_empty()).then(|| names.join(", "))
}

/// a title and a description (or summary), each a paragraph of its own
fn titled(v: &Option<Value>) -> String {
    let Some(v) = v else { return String::new() };
    let mut out = String::new();
    if let Some(t) = v.get("title").and_then(words) {
        let _ = writeln!(out, "{t}\n");
    }
    for k in ["description", "summary"] {
        if let Some(d) = v.get(k).and_then(words) {
            let _ = writeln!(out, "{d}\n");
        }
    }
    out
}

/// the facts of a value, one line: `key: value` for each key given, as code
fn facts(v: &Value, keys: &[(&str, &str)]) -> Option<String> {
    let all: Vec<String> = keys
        .iter()
        .filter_map(|(k, label)| {
            let w = words(v.get(k)?)?;
            Some(if label.is_empty() { format!("`{w}`") } else { format!("{label} `{w}`") })
        })
        .collect();
    (!all.is_empty()).then(|| all.join(" · "))
}

fn state(values: &[(String, Arc<Value>)], name: &str) -> String {
    let v = merged(values, &["states", name]);
    let mut out = titled(&v);
    let Some(v) = v else { return out };
    let mut line: Vec<String> = Vec::new();
    if v.get_str("type") == Some("final") {
        line.push("an exit (`type: final`)".to_string());
    }
    if v.get("goal").and_then(Value::as_bool) == Some(true) {
        line.push("the flow's goal".to_string());
    }
    if let Some(by) = v.get("by").and_then(words) {
        line.push(format!("by `{by}`"));
    }
    if let Some(invoke) = v.get("invoke") {
        for k in ["action", "flow", "external"] {
            if let Some(w) = invoke.get(k).and_then(words) {
                line.push(format!("runs {k} `{w}`"));
            }
        }
    }
    if !line.is_empty() {
        let _ = writeln!(out, "{}\n", line.join(" · "));
    }
    if let Some(on) = v.get_object("on") {
        let events: Vec<String> = on.keys().map(|e| format!("`{e}`")).collect();
        if !events.is_empty() {
            let _ = writeln!(out, "Handles {}.\n", events.join(", "));
        }
    }
    if v.get_array("always").is_some_and(|a| !a.is_empty()) {
        let _ = writeln!(out, "Left at once (`always`).\n");
    }
    out
}

/// one transition: its target, guard and effects, and its `say`
fn transition(t: &Value) -> String {
    match t {
        Value::String(target) => format!("→ `{target}`"),
        Value::Object(_) => {
            let mut out = t.get("target").and_then(words).map_or_else(|| "stays".to_string(), |w| format!("→ `{w}`"));
            if let Some(g) = t.get("guard").and_then(words) {
                let _ = write!(out, " if `{g}`");
            }
            if let Some(e) = t.get("effect").and_then(codes) {
                let _ = write!(out, ", does {e}");
            }
            if let Some(by) = t.get("by").and_then(words) {
                let _ = write!(out, ", by `{by}`");
            }
            if let Some(say) = t.get("say").and_then(words) {
                let _ = write!(out, ": {say}");
            }
            out
        }
        _ => String::new(),
    }
}

fn event(values: &[(String, Arc<Value>)], name: &str) -> String {
    let mut out = String::new();
    for (_, v) in values {
        let Some(states) = v.get_object("states") else { continue };
        for (state, s) in states.iter() {
            let Some(t) = s.get("on").and_then(|on| on.get(name)) else { continue };
            match t {
                Value::Array(list) => {
                    let _ = writeln!(out, "- in `{state}`, the first that holds:");
                    for t in list {
                        let _ = writeln!(out, "  - {}", transition(t));
                    }
                }
                t => {
                    let _ = writeln!(out, "- in `{state}` {}", transition(t));
                }
            }
        }
    }
    out
}

fn guard(values: &[(String, Arc<Value>)], name: &str) -> String {
    match merged(values, &["guards", name]).as_ref().and_then(words) {
        Some(expr) => format!("```\n{expr}\n```\n"),
        None => variable(values, name),
    }
}

fn variable(values: &[(String, Arc<Value>)], name: &str) -> String {
    let Some(v) = merged(values, &["context", name]) else { return String::new() };
    let mut out = String::new();
    if let Some(initial) = v.get("initial").and_then(words) {
        let _ = writeln!(out, "Starts as `{initial}`.\n");
    }
    let say = v.get("say");
    if let Some(list) = v.get_array("values") {
        for (i, value) in list.iter().enumerate() {
            if i == LISTED {
                let _ = writeln!(out, "- and {} more", list.len() - LISTED);
                break;
            }
            let w = words(value).unwrap_or_default();
            match say.and_then(|s| s.get(&w)).and_then(words) {
                Some(said) => {
                    let _ = writeln!(out, "- `{w}`: {said}");
                }
                None => {
                    let _ = writeln!(out, "- `{w}`");
                }
            }
        }
    }
    out
}

fn effect(values: &[(String, Arc<Value>)], name: &str) -> String {
    let Some(v) = merged(values, &["effects", name]) else { return String::new() };
    let mut out = String::new();
    if let Some(set) = v.get_object("set") {
        let all: Vec<String> =
            set.iter().map(|(k, v)| format!("`{k}` to `{}`", words(v).unwrap_or_else(|| v.to_js_string()))).collect();
        let _ = writeln!(out, "Sets {}.", all.join(", "));
    }
    if let Some(h) = v.get("havoc").and_then(codes) {
        let _ = writeln!(out, "Lets {h} take any value.");
    }
    out
}

fn node(
    index: &Index,
    t0: &mut T0,
    snap: &Snapshot,
    values: &[(String, Arc<Value>)],
    name: &str,
    given: &[Located],
) -> String {
    let Some(v) = merged(values, &["nodes", name]) else { return String::new() };
    let mut out = String::new();
    if let Some(f) = facts(&v, &[("type", ""), ("role", "role"), ("emits", "emits"), ("holds", "holds")]) {
        let _ = writeln!(out, "{f}\n");
    }
    if let Some(states) = v.get("in").and_then(codes) {
        let _ = writeln!(out, "Shown in {states}.\n");
    }
    // its words: each key it names, in each locale
    for k in ["name", "text", "value"] {
        let Some(key) = v.get(k).and_then(|w| w.get_str("key")) else { continue };
        let named = Symbol {
            kind: Kind::CatalogKey,
            name: key.into(),
            scope: given.first().map_or(Scope::Workspace, |(_, s)| s.scope.clone()),
            role: Role::Reference,
            bytes: 0..0,
        };
        let files: Vec<String> = index.resolve(&named).iter().map(|(p, _)| p.to_string()).collect();
        let catalogs: Vec<(String, Arc<Value>)> =
            files.into_iter().filter_map(|p| Some((p.clone(), t0.value(snap, &p)?))).collect();
        let _ = writeln!(out, "{k}: `{key}`");
        out.push_str(&catalog_key(&catalogs, key));
        out.push('\n');
    }
    out
}

fn catalog_key(values: &[(String, Arc<Value>)], name: &str) -> String {
    let mut out = String::new();
    for (path, v) in values {
        let locale = nodepath::basename(path);
        let locale = locale.strip_suffix(".json").unwrap_or(&locale);
        if let Some(w) = v.get(name).and_then(words) {
            let _ = writeln!(out, "- {locale}: {w}");
        }
    }
    out
}

fn action(
    index: &Index,
    t0: &mut T0,
    snap: &Snapshot,
    values: &[(String, Arc<Value>)],
    name: &str,
    given: &[Located],
) -> String {
    let v = merged(values, &["actions", name]);
    let mut out = titled(&v);
    let Some(v) = v else { return out };
    // the author's words on the action's key line and on each refusal's, where no `note` says them (delurio's own
    // graphs write them so)
    let said = comments(snap, given);
    if let Some(c) = said.first().filter(|(k, _)| k.is_empty()).map(|(_, c)| c) {
        let _ = writeln!(out, "{c}\n");
    }
    let mut line: Vec<String> = Vec::new();
    if let Some(r) = v.get("route").and_then(words) {
        line.push(format!("`{r}`"));
    }
    if let Some(m) = v.get("serverFn").and_then(words) {
        line.push(format!("server function `{m}`"));
    }
    if let Some(n) = v.get("needs").and_then(words) {
        line.push(format!("needs `{n}`"));
    }
    if let Some(r) = v.get("result").and_then(|r| r.get("returns")).and_then(words) {
        line.push(format!("returns `{r}`"));
    }
    if let Some(p) = v.get("planned").and_then(words) {
        line.push(format!("planned: {p}"));
    }
    if !line.is_empty() {
        let _ = writeln!(out, "{}\n", line.join(" · "));
    }
    // who may: each policy whose `do` lists it, in whichever of the domain's files
    let mut files: Vec<String> = index
        .references(given[0].1, false)
        .into_iter()
        .filter(|(_, s)| matches!(s.scope, Scope::DomainIn(_)))
        .map(|(p, _)| p.to_string())
        .collect();
    files.dedup();
    let mut may: Vec<String> = Vec::new();
    for f in files {
        let Some(value) = t0.value(snap, &f) else { continue };
        for p in value.get_array("policies").into_iter().flatten() {
            let lists = p.get_array("do").is_some_and(|d| d.iter().any(|a| a.as_str() == Some(name)));
            if !lists {
                continue;
            }
            let mut who = p.get("actor").and_then(words).map_or_else(|| "anyone".to_string(), |a| format!("`{a}`"));
            if let Some(n) = p.get("needs").and_then(words) {
                let _ = write!(who, " with `{n}`");
            }
            if let Some(w) = p.get("where").and_then(words) {
                let _ = write!(who, ", where {w}");
            }
            may.push(who);
        }
    }
    if may.is_empty() {
        let _ = writeln!(out, "No policy lists it.\n");
    } else {
        let _ = writeln!(out, "**Who may**");
        for m in may {
            let _ = writeln!(out, "- {m}");
        }
        out.push('\n');
    }
    if let Some(refusals) = v.get_object("refusals").filter(|r| !r.is_empty()) {
        let _ = writeln!(out, "**Refusals**");
        for (code, r) in refusals.iter() {
            let mut line = format!("- `{code}`");
            if let Some(f) = facts(r, &[("status", ""), ("redirect", "redirect")]) {
                let _ = write!(line, " {f}");
            }
            let comment = said.iter().find(|(k, _)| k == code).map(|(_, c)| c.clone());
            if let Some(n) = r.get("note").and_then(words).or(comment) {
                let _ = write!(line, ": {n}");
            }
            let _ = writeln!(out, "{line}");
        }
    }
    out
}

/// the comments on an action's key line (keyed "") and on its refusals' lines (keyed by their code), in each file
/// that writes of it, the first file's first: a line's own comment, after its value, in a block form the file writes
/// out line by line (`refusals:` and a code a line)
fn comments(snap: &Snapshot, given: &[Located]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (path, s) in given {
        let Some(text) = snap.text(path) else { continue };
        let Some(start) = text.get(..s.bytes.start).map(|b| b.rfind('\n').map_or(0, |i| i + 1)) else { continue };
        let mut lines = text[start..].split('\n');
        let Some(first) = lines.next() else { continue };
        let indent = |l: &str| l.len() - l.trim_start_matches(' ').len();
        let base = indent(first);
        if let Some(c) = comment_of(first).filter(|_| !out.iter().any(|(k, _)| k.is_empty())) {
            out.insert(0, (String::new(), c));
        }
        // the action's block: the lines below it indented more, and blank and comment lines among them; in it,
        // `refusals:` with its value below it, and each code's own line, at the indent of the first
        let mut refusals: Option<(usize, Option<usize>)> = None;
        for line in lines {
            let t = line.trim_start_matches(' ');
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let i = indent(line);
            if i <= base {
                break;
            }
            match refusals {
                Some((r, codes)) if i > r => {
                    let codes = codes.unwrap_or(i);
                    refusals = Some((r, Some(codes)));
                    if i == codes
                        && let (Some((code, _)), Some(c)) = (t.split_once(':'), comment_of(line))
                        && !out.iter().any(|(k, _)| k == code.trim())
                    {
                        out.push((code.trim().to_string(), c));
                    }
                }
                _ => {
                    let header = t
                        .strip_prefix("refusals:")
                        .is_some_and(|rest| rest.trim().is_empty() || rest.trim_start().starts_with('#'));
                    refusals = header.then_some((i, None));
                }
            }
        }
    }
    out
}

/// a line's comment: the text after a `#` that follows a space outside quotes; a quote opens where a quoted scalar may
/// start (after a space, `:`, `[`, `{`, `,` or `-`), so the apostrophe of `Kaydet'e` opens none
fn comment_of(line: &str) -> Option<String> {
    let (mut single, mut double, mut prev) = (false, false, ' ');
    let mut chars = line.char_indices();
    let opens = |p: char| matches!(p, ' ' | '\t' | ':' | '[' | '{' | ',' | '-');
    while let Some((i, c)) = chars.next() {
        match c {
            '\'' if single => single = false,
            '\'' if !double && opens(prev) => single = true,
            '"' if double => double = false,
            '"' if !single && opens(prev) => double = true,
            '\\' if double => {
                chars.next();
            }
            '#' if !single && !double && (prev == ' ' || prev == '\t') => {
                let c = line[i + 1..].trim();
                return (!c.is_empty()).then(|| c.to_string());
            }
            _ => {}
        }
        prev = c;
    }
    None
}

fn entity(values: &[(String, Arc<Value>)], name: &str) -> String {
    let v = merged(values, &["entities", name]);
    let mut out = titled(&v);
    let Some(v) = v else { return out };
    if let Some(k) = v.get("key").and_then(codes) {
        let _ = writeln!(out, "Key {k}.\n");
    }
    if let Some(p) = v.get("planned").and_then(words) {
        let _ = writeln!(out, "Planned: {p}\n");
    }
    if let Some(fields) = v.get_object("fields") {
        for (i, (f, schema)) in fields.iter().enumerate() {
            if i == LISTED {
                let _ = writeln!(out, "- and {} more", fields.len() - LISTED);
                break;
            }
            let mut line = format!("- `{f}`");
            if let Some(t) = schema.get("type").and_then(words) {
                let _ = write!(line, " {t}");
            }
            if let Some(r) = schema.get("references").and_then(words) {
                let _ = write!(line, " → `{r}`");
            }
            if let Some(s) = schema.get("sensitivity").and_then(words) {
                let _ = write!(line, " ({s})");
            }
            let _ = writeln!(out, "{line}");
        }
    }
    out
}

fn invariant(values: &[(String, Arc<Value>)], name: &str) -> String {
    let mut out = String::new();
    for (_, v) in values {
        let found = v.get_array("invariants").into_iter().flatten().find(|i| i.get_str("id") == Some(name));
        let Some(i) = found else { continue };
        if let Some(rule) = i.get("rule").and_then(words) {
            let _ = writeln!(out, "{rule}\n");
        }
        if let Some(f) = facts(i, &[("spec", ""), ("finding", "finding")]) {
            let _ = writeln!(out, "{f}\n");
        }
        if i.get("holds").and_then(Value::as_bool) == Some(false) {
            let _ = writeln!(out, "Does not hold (`holds: false`).\n");
        }
        break;
    }
    out
}

fn page(values: &[(String, Arc<Value>)], name: &str) -> String {
    let v = merged(values, &["pages", name]);
    let mut out = titled(&v);
    if let Some(f) = v.as_ref().and_then(|v| facts(v, &[("route", ""), ("frame", "in frame")])) {
        let _ = writeln!(out, "{f}\n");
    }
    out
}

fn graph(values: &[(String, Arc<Value>)]) -> String {
    let v = values.first().map(|(_, v)| Value::clone(v));
    let mut out = titled(&v);
    if let Some(s) = v.as_ref().and_then(|v| v.get("status")).and_then(words) {
        let _ = writeln!(out, "Status `{s}`.\n");
    }
    out
}
