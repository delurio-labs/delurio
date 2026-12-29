//! A product's claims (SPEC.md §15). claims.yaml, at the root of a product's graphs, names what lists its API operations
//! and its pages (`sources`: OpenAPI documents, and the route trees TanStack Router generates) and gives each of them one
//! entry with one class: the flows that cover it, a plain resource, stateless, system, or pending. `check_claims` holds
//! the entries to the sources in both directions, and each claim by a flow to the flow, which lists it back: under
//! `claims` in its flow.yaml, or by the route of an action it invokes. The pending entries a change adds, and the code
//! that changed without the graph that names it, are held by `delurio claims` (claims_change.rs), which reads a base.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;

use crate::domain::{DomainPart, in_reading_order, merge_domain};
use crate::error::At;
use crate::graph::read_error;
use crate::js::{self, Object, Value};
use crate::nodepath::{dirname, is_absolute, join2};
use crate::openapi::{read_document, route_parts, template};
use crate::schemas::{CLAIMS_FILE, FORMAT, SchemaKind, schema_kind_of};
use crate::sources;
use crate::yaml::{key_at, read_yaml};

pub const SOURCE: &str = "claims-source";
pub const MISSING: &str = "claim-missing";
pub const GONE: &str = "claim-gone";
pub const TWICE: &str = "claim-twice";
pub const FLOW_UNKNOWN: &str = "claim-flow-unknown";
pub const UNLISTED: &str = "claim-unlisted";
pub const ENTITY_UNKNOWN: &str = "claim-entity-unknown";
pub const PENDING: &str = "claim-pending";

/// what a source is read from: the key it gives under `sources.<name>`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adapter {
    Openapi,
    Tanstack,
}

impl Adapter {
    fn key(self) -> &'static str {
        match self {
            Adapter::Openapi => "openapi",
            Adapter::Tanstack => "tanstack",
        }
    }

    fn of(source: &Value) -> Option<Adapter> {
        [Adapter::Openapi, Adapter::Tanstack].into_iter().find(|a| source.get(a.key()).is_some())
    }

    /// what one of its entries is, in words
    fn one(self) -> &'static str {
        match self {
            Adapter::Openapi => "an operation",
            Adapter::Tanstack => "a route",
        }
    }

    /// an entry as it is compared, its parameters' names left out: `POST /notes/{}/archive`, `/notes/{}`; None for a
    /// text that is no entry of this adapter
    fn shape(self, entry: &str) -> Option<String> {
        match self {
            Adapter::Openapi => {
                let (method, path) = route_parts(entry)?;
                path.starts_with('/').then(|| format!("{method} {}", template(&path).0))
            }
            Adapter::Tanstack => entry.starts_with('/').then(|| page_shape(&page_path(entry))),
        }
    }
}

/// a route's path as TanStack Router writes it, in the graph's spelling (SPEC.md §6): `/w/$workspace` is
/// `/w/{workspace}`, `/files/$` is `/files/{...path}`, `/{-$locale}/about` is `/{locale?}/about`, and `/{$name}.txt` is
/// `/{name}.txt`; a path already in the graph's spelling, or with `:name`, is given in it too
pub fn page_path(path: &str) -> String {
    let segments: Vec<String> = path
        .split('/')
        .map(|s| {
            if s == "$" {
                return "{...path}".to_string();
            }
            if let Some(name) = s.strip_prefix('$').or_else(|| s.strip_prefix(':'))
                && !name.is_empty()
            {
                return format!("{{{name}}}");
            }
            let (Some(open), Some(close)) = (s.find('{'), s.rfind('}')) else { return s.to_string() };
            if close < open {
                return s.to_string();
            }
            let (before, inner, after) = (&s[..open], &s[open + 1..close], &s[close + 1..]);
            let inner = if inner == "$" {
                "...path".to_string()
            } else if let Some(name) = inner.strip_prefix("-$") {
                format!("{name}?")
            } else {
                inner.strip_prefix('$').unwrap_or(inner).to_string()
            };
            format!("{before}{{{inner}}}{after}")
        })
        .collect();
    let path = segments.join("/");
    match path.strip_suffix('/') {
        Some(p) if !p.is_empty() => p.to_string(),
        _ => path,
    }
}

/// a page's path in the graph's spelling as it is compared: each parameter without its name, a catch-all and an
/// optional parameter apart from a plain one
fn page_shape(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { break };
        let inner = &rest[open + 1..open + close];
        out.push_str(&rest[..open]);
        out.push_str(if inner.starts_with("...") {
            "{...}"
        } else if inner.ends_with('?') {
            "{?}"
        } else {
            "{}"
        });
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

/// the paths of a route tree TanStack Router generates (`routeTree.gen.ts`), in its order and the graph's spelling: the
/// keys of its `FileRoutesByTo`, the paths a link may go to. A layout with an index page is that page, and a layout with
/// no path of its own is none. The file is read as text, and nothing of it runs.
pub fn read_route_tree(text: &str) -> Result<Vec<String>, String> {
    const HEAD: &str = "interface FileRoutesByTo";
    let none = || {
        "is no route tree TanStack Router generated: it has no FileRoutesByTo (a tree generated with disableTypes has none)"
            .to_string()
    };
    let at = text.find(HEAD).ok_or_else(none)?;
    let rest = &text[at + HEAD.len()..];
    let body = &rest[rest.find('{').ok_or_else(none)? + 1..];
    let mut paths: Vec<String> = Vec::new();
    let mut chars = body.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '}' => return Ok(paths),
            '\'' | '"' => {
                let start = i + 1;
                let end = loop {
                    match chars.next() {
                        Some((j, d)) if d == c => break j,
                        Some((_, '\\')) => {
                            chars.next();
                        }
                        Some(_) => {}
                        None => return Err(none()),
                    }
                };
                if body[end + 1..].trim_start().starts_with(':') && body[start..end].starts_with('/') {
                    let path = page_path(&body[start..end].replace('\\', ""));
                    if !paths.contains(&path) {
                        paths.push(path);
                    }
                }
            }
            _ => {}
        }
    }
    Err(none())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimProblem {
    pub rule: &'static str,
    pub file: String, // as found: absolute when the check was given absolute folders
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub graph: String, // the product's id for a claims file, the flow's for a flow
    /// what it is about, stable when lines move: claims/<source>/<entry>
    pub element: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClaimsCheck {
    pub problems: Vec<ClaimProblem>,
    /// the files the sources name: under --no-app, not looked for
    pub sources: usize,
}

/// a graph file read: where it is, its text and its map
struct Read {
    file: String,
    text: String,
    doc: Object,
    id: String,
}

fn read_map(file: &str) -> Option<Read> {
    let text = sources::read_text(file).ok()?;
    let Ok(Value::Object(doc)) = read_yaml(&text) else { return None };
    if doc.get("schema").and_then(Value::as_str).is_some_and(|s| s != FORMAT) {
        return None;
    }
    let id = doc.get("id").and_then(Value::as_str).unwrap_or(CLAIMS_FILE).to_string();
    Some(Read { file: file.to_string(), text, doc, id })
}

impl Read {
    fn problem(&self, rule: &'static str, path: &[&str], message: String, element: String) -> ClaimProblem {
        let At { line, column } = key_at(&self.text, path);
        ClaimProblem { rule, file: self.file.clone(), line, column, message, graph: self.id.clone(), element }
    }

    /// the entries of a source, by its name
    fn entries(&self, source: &str) -> Option<&Object> {
        self.doc.get("claims")?.get_object(source)
    }

    fn adapter(&self, source: &str) -> Option<Adapter> {
        self.doc.get("sources")?.get(source).and_then(Adapter::of)
    }
}

/// a flow as the claims read it
struct Flow {
    read: Read,
    /// the claims file it is under: the nearest at or above its folder
    registry: Option<String>,
    /// the routes of the actions it invokes, as an operation is compared
    routes: HashSet<String>,
}

impl Flow {
    /// what its `claims` lists of a source, as written
    fn listed(&self, source: &str) -> Vec<&str> {
        let list = self.read.doc.get("claims").and_then(|c| c.get_array(source));
        list.map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
    }

    fn lists(&self, source: &str, adapter: Adapter, shape: &str) -> bool {
        (adapter == Adapter::Openapi && self.routes.contains(shape))
            || self.listed(source).iter().any(|e| adapter.shape(e).as_deref() == Some(shape))
    }
}

/// a domain's id, the route of each of its actions as an operation is compared, and its entities
struct Domain {
    id: Option<String>,
    routes: HashMap<String, String>,
    entities: HashSet<String>,
}

fn domains_of(files: &[String]) -> Vec<Domain> {
    let mut by_dir: IndexMap<String, Vec<String>> = IndexMap::new();
    for f in files.iter().filter(|f| schema_kind_of(f) == Some(SchemaKind::Domain)) {
        by_dir.entry(dirname(f)).or_default().push(f.clone());
    }
    by_dir
        .values()
        .map(|list| {
            let parts: Vec<DomainPart> = in_reading_order(list)
                .into_iter()
                .map(|file| DomainPart { text: sources::read_text(&file).unwrap_or_default(), file })
                .collect();
            let merged = merge_domain(&parts);
            let keys = |of: &str| merged.doc.get(of).and_then(Value::as_object);
            let routes = keys("actions")
                .into_iter()
                .flat_map(Object::iter)
                .filter_map(|(name, a)| Some((name.clone(), Adapter::Openapi.shape(a.get_str("route")?)?)))
                .collect();
            let entities = keys("entities").into_iter().flat_map(Object::keys).cloned().collect();
            Domain { id: merged.id.clone(), routes, entities }
        })
        .collect()
}

/// the nearest claims file at or above a folder, up to the repository's root (the first folder that holds .git)
fn nearest_claims(dir: &str) -> Option<String> {
    let mut d = dir.to_string();
    loop {
        let file = join2(&d, CLAIMS_FILE);
        if sources::is_file(&file) && schema_kind_of(&file) == Some(SchemaKind::Claims) {
            return Some(file);
        }
        let up = dirname(&d);
        if sources::exists(&join2(&d, ".git")) || up == d {
            return None;
        }
        d = up;
    }
}

/// the actions a flow's states invoke
pub(crate) fn invoked(flow: &Object) -> Vec<&str> {
    let states = flow.get("states").and_then(Value::as_object);
    states.into_iter().flat_map(Object::values).filter_map(|s| s.get("invoke")?.get_str("action")).collect()
}

/// every claims file among `files` held to its sources and to the flows under its folder, and every flow among them
/// that lists claims held to the claims file above it; `app` is the application's repository root, None for --no-app
pub fn check_claims(files: &[String], app: Option<&str>) -> ClaimsCheck {
    let mut out = ClaimsCheck::default();
    let registries: Vec<Read> = files
        .iter()
        .filter(|f| schema_kind_of(f) == Some(SchemaKind::Claims))
        .filter_map(|f| read_map(f)) // the schema rule says why one cannot be read
        .collect();
    let flow_files = files.iter().filter(|f| schema_kind_of(f) == Some(SchemaKind::Flow));
    let flows: Vec<Read> = flow_files
        .filter_map(|f| read_map(f))
        .filter(|f| !registries.is_empty() || f.doc.contains_key("claims"))
        .collect();
    if registries.is_empty() && flows.is_empty() {
        return out;
    }
    let domains = if registries.is_empty() { Vec::new() } else { domains_of(files) };
    let flows: Vec<Flow> = flows
        .into_iter()
        .map(|read| {
            let named = read.doc.get("domain").and_then(Value::as_str);
            let domain = domains.iter().find(|d| named.is_some() && d.id.as_deref() == named);
            let routes = domain
                .map(|d| invoked(&read.doc).iter().filter_map(|a| d.routes.get(*a).cloned()).collect())
                .unwrap_or_default();
            Flow { registry: nearest_claims(&dirname(&read.file)), routes, read }
        })
        .collect();
    for r in &registries {
        let under: Vec<&Flow> = flows.iter().filter(|f| f.registry.as_deref() == Some(r.file.as_str())).collect();
        check_registry(r, &under, &domains, app, &mut out);
    }
    // a flow's own list, held to the claims file above it, which another folder's check may have
    let mut above: HashMap<&str, Option<Read>> = HashMap::new();
    for f in flows.iter().filter(|f| f.read.doc.contains_key("claims")) {
        let registry = f.registry.as_deref().map(|r| above.entry(r).or_insert_with(|| read_map(r)).as_ref());
        check_flow(f, registry, &mut out.problems);
    }
    out
}

/// what a source lists: each operation or path as it is said, by its shape, with the file that has it; None once a file
/// of it cannot be read, as what it lists is then not known
fn listed(
    r: &Read,
    name: &str,
    adapter: Adapter,
    app: &str,
    out: &mut Vec<ClaimProblem>,
) -> Option<IndexMap<String, (String, String)>> {
    let mut all: IndexMap<String, (String, String)> = IndexMap::new();
    let mut whole = true;
    for path in source_files(r, name, adapter) {
        let abs = if is_absolute(path) { path.to_string() } else { join2(app, path) };
        let read = if !sources::is_file(&abs) {
            Err(if sources::exists(&abs) { "is a folder" } else { "does not exist" }.to_string())
        } else {
            sources::read_text(&abs).map_err(|e| format!("cannot be read: {}", read_error(&e, path))).and_then(|text| {
                Ok(match adapter {
                    Adapter::Openapi => read_document(&text, path)?.operations.iter().map(|o| o.said()).collect(),
                    Adapter::Tanstack => read_route_tree(&text)?,
                })
            })
        };
        match read {
            Ok(entries) => {
                for said in entries {
                    if let Some(shape) = adapter.shape(&said) {
                        all.entry(shape).or_insert_with(|| (said, path.to_string()));
                    }
                }
            }
            Err(why) => {
                whole = false;
                let at = ["sources", name, adapter.key()];
                out.push(r.problem(
                    SOURCE,
                    &at,
                    format!("{path}, of the source {name}, {why}"),
                    format!("sources/{name}/{path}"),
                ));
            }
        }
    }
    whole.then_some(all)
}

fn source_files<'r>(r: &'r Read, name: &str, adapter: Adapter) -> Vec<&'r str> {
    match r.doc.get("sources").and_then(|s| s.get(name)).and_then(|s| s.get(adapter.key())) {
        Some(Value::String(one)) => vec![one],
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn check_registry(r: &Read, flows: &[&Flow], domains: &[Domain], app: Option<&str>, out: &mut ClaimsCheck) {
    let empty = Object::new();
    let named = r.doc.get("sources").and_then(Value::as_object).unwrap_or(&empty);
    let problems = &mut out.problems;
    for name in named.keys() {
        let Some(adapter) = r.adapter(name) else { continue }; // the schema rule says so
        out.sources += source_files(r, name, adapter).len();
        let listed = app.and_then(|app| listed(r, name, adapter, app, problems));
        let entries = r.entries(name).unwrap_or(&empty);
        let mut seen: HashMap<String, &str> = HashMap::new();
        for (entry, class) in entries.iter() {
            let at = ["claims", name, entry];
            let element = format!("claims/{name}/{entry}");
            let Some(shape) = adapter.shape(entry) else {
                let how = match adapter {
                    Adapter::Openapi => "an entry of an OpenAPI document is METHOD /path",
                    Adapter::Tanstack => {
                        "an entry of a route tree is a path alone, /notes/{id}, as the tree gives no method"
                    }
                };
                problems.push(r.problem(GONE, &at, format!("{entry} is nothing {name} can have: {how}"), element));
                continue;
            };
            if let Some(first) = seen.get(&shape) {
                let message = format!("{entry} is {} {name} gives an entry already, as {first}", adapter.one());
                problems.push(r.problem(TWICE, &at, message, element));
                continue;
            }
            if let Some(listed) = &listed
                && !listed.contains_key(&shape)
            {
                let message = format!("{entry} is no longer in {name}: take out its entry");
                problems.push(r.problem(GONE, &at, message, element.clone()));
            }
            seen.insert(shape.clone(), entry);
            check_class(r, &at, entry, &shape, adapter, class, flows, domains, problems);
        }
        for (shape, (said, file)) in listed.iter().flatten() {
            if !seen.contains_key(shape) {
                let at: &[&str] = if r.entries(name).is_some() { &["claims", name] } else { &["sources", name] };
                let message = format!(
                    "{said} is {} of {file} and has no entry under claims.{name}: name the flows that cover it, or class it resource, stateless or system",
                    adapter.one()
                );
                problems.push(r.problem(MISSING, at, message, format!("claims/{name}/{said}")));
            }
        }
    }
    for name in r.doc.get("claims").and_then(Value::as_object).unwrap_or(&empty).keys() {
        if !named.contains_key(name) {
            let message = format!("claims.{name} has entries, and sources gives no {name}");
            problems.push(r.problem(GONE, &["claims", name], message, format!("claims/{name}")));
        }
    }
}

/// an entry's class held to what it names: its flows, each of which lists it back, or its entity
#[allow(clippy::too_many_arguments)]
fn check_class(
    r: &Read,
    at: &[&str; 3],
    entry: &str,
    shape: &str,
    adapter: Adapter,
    class: &Value,
    flows: &[&Flow],
    domains: &[Domain],
    out: &mut Vec<ClaimProblem>,
) {
    let source = at[1];
    let element = format!("claims/{source}/{entry}");
    for (i, id) in class.get_array("flows").into_iter().flatten().enumerate() {
        let Some(id) = id.as_str() else { continue };
        let i = i.to_string();
        let at = [at[0], at[1], at[2], "flows", &i];
        let element = format!("{element}/flows/{id}");
        let of_id: Vec<&&Flow> = flows.iter().filter(|f| f.read.id == id).collect();
        if of_id.is_empty() {
            let message = format!("{entry} is claimed by {id}, and no flow under this file's folder has that id");
            out.push(r.problem(FLOW_UNKNOWN, &at, message, element));
        } else if !of_id.iter().any(|f| f.lists(source, adapter, shape)) {
            let or = if adapter == Adapter::Openapi { ", or invoke the action whose route it is" } else { "" };
            let message = format!(
                "{entry} is claimed by {id}, which does not list it: give its flow.yaml claims: {{ {source}: [\"{entry}\"] }}{or}"
            );
            out.push(r.problem(UNLISTED, &at, message, element));
        }
    }
    if let Some(entity) = class.get_str("resource")
        && !domains.iter().any(|d| d.entities.contains(entity))
    {
        let at = [at[0], at[1], at[2], "resource"];
        let message = format!("{entry} is classed as the resource {entity}, and no domain has an entity of that name");
        out.push(r.problem(ENTITY_UNKNOWN, &at, message, format!("{element}/resource")));
    }
    if let Some(pending) = class.get_object("pending") {
        let issue = match pending.get("issue") {
            Some(Value::String(s)) => s.clone(),
            Some(n) => format!("#{}", js::to_js_string(n)),
            None => "no issue".to_string(),
        };
        let until = pending.get("until").and_then(Value::as_str).unwrap_or("no day given");
        let message = format!("{entry} has no graph yet: {issue}, until {until}");
        out.push(r.problem(PENDING, at, message, element));
    }
}

/// a flow's own list held to the claims file above it: each entry it lists names the flow. `registry` is None when there
/// is none above it, and holds None when it cannot be read, which its schema rule says
fn check_flow(f: &Flow, registry: Option<Option<&Read>>, out: &mut Vec<ClaimProblem>) {
    let id = &f.read.id;
    let Some(registry) = registry else {
        let message = format!("{id} lists what it covers, and no {CLAIMS_FILE} is in its folder or above it");
        out.push(f.read.problem(UNLISTED, &["claims"], message, "flow.yaml#/claims".to_string()));
        return;
    };
    let Some(registry) = registry else { return };
    let empty = Object::new();
    let lists = f.read.doc.get("claims").and_then(Value::as_object).unwrap_or(&empty);
    for source in lists.keys() {
        let Some(adapter) = registry.adapter(source) else {
            let message =
                format!("{id} lists what it covers of {source}, and the sources of {CLAIMS_FILE} have no {source}");
            out.push(f.read.problem(UNLISTED, &["claims", source], message, format!("flow.yaml#/claims/{source}")));
            continue;
        };
        let entries = registry.entries(source).unwrap_or(&empty);
        for (i, said) in f.listed(source).into_iter().enumerate() {
            let shape = adapter.shape(said);
            let entry = entries.iter().find(|(e, _)| shape.is_some() && adapter.shape(e) == shape);
            let why = match entry {
                None => format!("{CLAIMS_FILE} has no entry for it under claims.{source}"),
                Some((entry, class)) => {
                    let flows = class.get_array("flows").map(Vec::as_slice).unwrap_or_default();
                    if flows.iter().any(|x| x.as_str() == Some(id)) {
                        continue;
                    }
                    format!("the flows of its entry in {CLAIMS_FILE}, {entry}, do not name {id}")
                }
            };
            let i = i.to_string();
            let element = format!("flow.yaml#/claims/{source}/{said}");
            out.push(f.read.problem(
                UNLISTED,
                &["claims", source, &i],
                format!("{id} lists {said}, and {why}"),
                element,
            ));
        }
    }
}

/// a pending entry: its source, how it is written, and how it is compared
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub source: String,
    pub entry: String,
    pub shape: String,
}

/// the pending entries of a claims file's text; Err when it is no map
pub fn pending_of(text: &str) -> Result<Vec<Pending>, String> {
    let doc = read_yaml(text).map_err(|e| e.first_line().to_string())?;
    if !doc.is_object() {
        return Err("it is not a map".to_string());
    }
    let mut out = Vec::new();
    for (source, entries) in doc.get_object("claims").into_iter().flat_map(Object::iter) {
        let adapter = doc.get("sources").and_then(|s| s.get(source)).and_then(Adapter::of);
        for (entry, class) in entries.as_object().into_iter().flat_map(Object::iter) {
            if class.get("pending").is_some() {
                let shape = adapter.and_then(|a| a.shape(entry)).unwrap_or_else(|| entry.clone());
                out.push(Pending { source: source.clone(), entry: entry.clone(), shape });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_s_path_in_the_graph_s_spelling() {
        for (tanstack, graph) in [
            ("/", "/"),
            ("/sign-in/", "/sign-in"),
            ("/w/$workspace/p/$project", "/w/{workspace}/p/{project}"),
            ("/files/$", "/files/{...path}"),
            ("/{-$locale}/about", "/{locale?}/about"),
            ("/notes/{$id}.txt", "/notes/{id}.txt"),
            ("/v{$version}/{$}", "/v{version}/{...path}"),
            ("/w/:workspace", "/w/{workspace}"),
            ("/.well-known/oauth-protected-resource", "/.well-known/oauth-protected-resource"),
        ] {
            assert_eq!(page_path(tanstack), graph, "{tanstack}");
            assert_eq!(page_path(graph), graph, "{graph} is its own spelling");
        }
        let shape = |e: &str| Adapter::Tanstack.shape(e);
        assert_eq!(shape("/w/$workspace"), shape("/w/{id}"));
        assert_ne!(shape("/files/$"), shape("/files/{id}"));
        assert_ne!(shape("/{-$locale}"), shape("/{locale}"));
        assert_eq!(shape("GET /users"), None);
        assert_eq!(Adapter::Openapi.shape("post /x/:id/y"), Some("POST /x/{}/y".to_string()));
        assert_eq!(Adapter::Openapi.shape("/x"), None);
    }

    #[test]
    fn a_route_tree_s_paths() {
        // the generator's own layout, with the pathless layout an old release gives as '', and a line a formatter broke
        let tree = "import { Route as rootRouteImport } from './routes/__root'\n\
            export interface FileRoutesByFullPath {\n  '/all': typeof AllRoute\n}\n\
            export interface FileRoutesByTo {\n  '': typeof AuthedRoute\n  '/': typeof IndexRoute\n  '/sign-in': typeof SignInIndexRoute\n  '/w/$workspace':\n    typeof WRoute\n}\n\
            export interface FileRoutesById {\n  '/_authed': typeof AuthedRoute\n}\n";
        let want = ["/", "/sign-in", "/w/{workspace}"].map(String::from).to_vec();
        assert_eq!(read_route_tree(tree), Ok(want.clone()));
        // double quotes and semicolons, as the generator writes them when it is told to
        assert_eq!(read_route_tree(&tree.replace('\'', "\"").replace("Route\n", "Route;\n")), Ok(want));
        assert_eq!(read_route_tree("export interface FileRoutesByTo {}\n"), Ok(vec![]));
        assert!(read_route_tree("export const routeTree = rootRoute\n").is_err());
        assert!(read_route_tree("export interface FileRoutesByTo {\n  '/x': typeof X\n").is_err(), "cut short");
    }
}
