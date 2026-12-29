//! The app's OpenAPI documents (SPEC.md §5, The app's OpenAPI documents). A domain names them at the top, `openapi:`
//! a map of a name to a path from the application's repository root, and `check` holds the domain to them in both
//! directions: every route of an action that is not planned is an operation of theirs, and every operation of theirs
//! is the route of an action. What the graph writes of an action is held to its operation: the operationId, the
//! request body, the query parameters, the success response, the refusals and the security requirement. Only what the
//! graph writes is held, and a document is read, never written. Under --no-app no document is opened, and they are
//! only counted.

use std::collections::{BTreeMap, BTreeSet};

use crate::domain::{DomainPart, in_reading_order, merge_domain};
use crate::error::At;
use crate::js::{self, Object, Value};
use crate::nodepath::{dirname, is_absolute, join2};
use crate::schemas::{SchemaKind, schema_kind_of};
use crate::sources::{self, Kind};
use crate::yaml::{key_at, read_yaml};

/// the rules of this module, each one line of the check's rules
pub const RULES: [&str; 9] =
    [UNREADABLE, ROUTE, PLANNED_BUILT, OPERATION_ID, UNBOUND, SCHEMA, CREDENTIAL, REFUSAL, SECURITY];
pub const UNREADABLE: &str = "openapi-unreadable";
pub const ROUTE: &str = "openapi-route";
pub const PLANNED_BUILT: &str = "openapi-planned-built";
pub const OPERATION_ID: &str = "openapi-operation-id";
pub const UNBOUND: &str = "openapi-operation-unbound";
pub const SCHEMA: &str = "openapi-schema";
pub const CREDENTIAL: &str = "openapi-credential";
pub const REFUSAL: &str = "openapi-refusal";
pub const SECURITY: &str = "openapi-security";

/// the methods of a path item, in the order OpenAPI lists them
const METHODS: [&str; 8] = ["get", "put", "post", "delete", "options", "head", "patch", "trace"];

/// an OpenAPI document read: its root, and each of its operations
#[derive(Debug, Clone)]
pub struct Document {
    pub root: Value,
    pub operations: Vec<Operation>,
}

/// an operation of a document, at its method and address
#[derive(Debug, Clone)]
pub struct Operation {
    pub method: String,  // upper case: POST
    pub address: String, // the path of the document's first server, then the key of `paths`: /v1/payments/{id}
    pub op: Value,
    /// the parameters the path item gives all its operations
    pub shared: Vec<Value>,
}

impl Operation {
    pub fn said(&self) -> String {
        format!("{} {}", self.method, self.address)
    }

    pub fn operation_id(&self) -> Option<&str> {
        self.op.get_str("operationId")
    }
}

/// a document's text read as OpenAPI 3.0 or 3.1, as JSON when its name says so and as YAML otherwise; why not, in words
pub fn read_document(text: &str, path: &str) -> Result<Document, String> {
    let root = if path.ends_with(".json") {
        js::json_parse(text).map_err(|e| format!("is not JSON: {}", e.message))?
    } else {
        read_yaml(text).map_err(|e| format!("is not YAML: {}", e.first_line()))?
    };
    if !root.is_object() {
        return Err("is not an OpenAPI document: it is not a map".to_string());
    }
    let version = match root.get("openapi") {
        Some(Value::String(v)) => v.clone(),
        Some(v) => js::to_js_string(v),
        None if root.get("swagger").is_some() => {
            return Err(format!(
                "is Swagger {}: the check reads OpenAPI 3.0 and 3.1",
                root.get("swagger").map(js::to_js_string).unwrap_or_default()
            ));
        }
        None => return Err("is not an OpenAPI document: it says no openapi version".to_string()),
    };
    if !(version.starts_with("3.0.") || version.starts_with("3.1.")) {
        return Err(format!("says openapi: {version}; the check reads OpenAPI 3.0 and 3.1"));
    }
    let base = server_path(&root);
    let mut operations = Vec::new();
    if let Some(paths) = root.get_object("paths") {
        for (key, item) in paths.iter() {
            let item = deref(&root, item);
            let shared = item.get_array("parameters").cloned().unwrap_or_default();
            for m in METHODS {
                if let Some(op) = item.get(m).filter(|o| o.is_object()) {
                    operations.push(Operation {
                        method: m.to_uppercase(),
                        address: format!("{base}{key}"),
                        op: op.clone(),
                        shared: shared.clone(),
                    });
                }
            }
        }
    }
    Ok(Document { root, operations })
}

/// the path of the document's first server, without its last `/`: `https://pay.example/api/` gives `/api`, none gives
/// the empty path; a variable in it is its default
fn server_path(root: &Value) -> String {
    let Some(server) = root.get_array("servers").and_then(|s| s.first()) else { return String::new() };
    let Some(url) = server.get_str("url") else { return String::new() };
    let mut url = url.to_string();
    if let Some(vars) = server.get_object("variables") {
        for (name, var) in vars.iter() {
            if let Some(d) = var.get("default") {
                url = url.replace(&format!("{{{name}}}"), &js::to_js_string(d));
            }
        }
    }
    let path = match url.find("://") {
        Some(i) => url[i + 3..].find('/').map_or("", |j| &url[i + 3 + j..]).to_string(),
        None => url,
    };
    let path = path.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    path.to_string()
}

/// what a local `$ref` points at, followed until it is no `$ref`; a `$ref` that names nothing of the document, or
/// another document, is itself
pub fn deref<'a>(root: &'a Value, v: &'a Value) -> &'a Value {
    let mut v = v;
    for _ in 0..64 {
        let Some(r) = v.get_str("$ref") else { return v };
        let Some(target) = r.strip_prefix('#').and_then(|p| pointer_get(root, p)) else { return v };
        v = target;
    }
    v
}

fn pointer_get<'a>(root: &'a Value, ptr: &str) -> Option<&'a Value> {
    if ptr.is_empty() {
        return Some(root);
    }
    let mut v = root;
    for seg in ptr.strip_prefix('/')?.split('/') {
        let seg = seg.replace("~1", "/").replace("~0", "~").replace("%7B", "{").replace("%7D", "}");
        v = match v {
            Value::Object(o) => o.get(&seg)?,
            Value::Array(a) => a.get(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(v)
}

/// a route's method and path, the path's `:id` read as `{id}` and its query left out: `POST /v1/payments/{id}`
pub fn route_parts(route: &str) -> Option<(String, String)> {
    let (method, path) = route.trim().split_once(' ')?;
    let path = path.trim().split(['?', '#']).next().unwrap_or("");
    let path = path
        .split('/')
        .map(|seg| match seg.strip_prefix(':') {
            Some(name) if !name.is_empty() => format!("{{{name}}}"),
            _ => seg.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/");
    Some((method.to_uppercase(), path))
}

/// an address with each path parameter as `{}`, and the parameters' names in order
pub fn template(address: &str) -> (String, Vec<String>) {
    let mut shape = String::new();
    let mut names = Vec::new();
    let mut rest = address;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { break };
        shape.push_str(&rest[..open]);
        shape.push_str("{}");
        names.push(rest[open + 1..open + close].to_string());
        rest = &rest[open + close + 1..];
    }
    shape.push_str(rest);
    (shape, names)
}

// ---------------------------------------------------------------------------------------------------------------------
// JSON Schema, as the check compares it

/// what a JSON Schema says of its values, as the check compares it: its types, whether it may be null, its values, its
/// format, its properties and which are required, its items, and the schemas it is one of. `None` is not said. A
/// schema the check cannot read (a `$ref` to another document, a cycle) is opaque, and is compared with nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    pub opaque: bool,
    pub types: Option<BTreeSet<String>>, // without "null"
    pub nullable: Option<bool>,
    pub values: Option<BTreeSet<String>>, // `enum` and `const`, each as JSON, without null
    pub format: Option<String>,
    pub properties: Option<BTreeMap<String, Shape>>,
    pub required: Option<BTreeSet<String>>,
    pub items: Option<Box<Shape>>,
    pub any_of: Option<Vec<Shape>>,
    pub write_only: bool,
}

impl Shape {
    /// `{ type: "null" }`, and nothing more
    fn is_null_only(&self) -> bool {
        self.nullable == Some(true)
            && self.types.as_ref().is_none_or(BTreeSet::is_empty)
            && self.values.is_none()
            && self.properties.is_none()
            && self.items.is_none()
            && self.any_of.is_none()
    }

    /// what `other` says that this does not, taken in: one schema of `allOf`, or the one schema of an `anyOf` but null
    fn take(&mut self, other: Shape) {
        self.opaque |= other.opaque;
        self.write_only |= other.write_only;
        if self.types.is_none() {
            self.types = other.types;
        }
        if self.nullable.is_none() {
            self.nullable = other.nullable;
        }
        if self.values.is_none() {
            self.values = other.values;
        }
        if self.format.is_none() {
            self.format = other.format;
        }
        if self.items.is_none() {
            self.items = other.items;
        }
        if self.any_of.is_none() {
            self.any_of = other.any_of;
        }
        if let Some(props) = other.properties {
            let mine = self.properties.get_or_insert_with(BTreeMap::new);
            for (k, v) in props {
                mine.entry(k).or_insert(v);
            }
        }
        if let Some(req) = other.required {
            self.required.get_or_insert_with(BTreeSet::new).extend(req);
        }
    }

    /// the codes a problem details' schema lists: the values of its `type` or its `code`, in each schema it is one of
    pub fn codes(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if let Some(props) = &self.properties {
            for key in ["type", "code"] {
                if let Some(values) = props.get(key).and_then(|p| p.values.as_ref()) {
                    out.extend(values.iter().map(|v| unquote(v)));
                }
            }
        }
        for alt in self.any_of.iter().flatten() {
            out.extend(alt.codes());
        }
        out
    }
}

/// a value written as JSON, as text again when it is a string
fn unquote(json: &str) -> String {
    match js::json_parse(json) {
        Ok(Value::String(s)) => s,
        _ => json.to_string(),
    }
}

/// a JSON Schema read as the check compares it; `root` is the document its `$ref`s are read in (the domain itself, for the graph's)
pub fn shape_of(v: &Value, root: Option<&Value>) -> Shape {
    shape_in(v, root, &mut Vec::new())
}

fn shape_in(v: &Value, root: Option<&Value>, seen: &mut Vec<String>) -> Shape {
    let Value::Object(o) = v else { return Shape::default() };
    if let Some(r) = o.get("$ref").and_then(Value::as_str) {
        let target = root.and_then(|root| r.strip_prefix('#').and_then(|p| pointer_get(root, p)));
        let Some(target) = target.filter(|_| !seen.iter().any(|s| s == r)) else {
            return Shape { opaque: true, ..Shape::default() };
        };
        seen.push(r.to_string());
        let mut s = shape_in(target, root, seen);
        seen.pop();
        // OpenAPI 3.1 lets a `$ref` sit beside other keywords
        let mut rest = o.clone();
        rest.remove("$ref");
        if !rest.is_empty() {
            let mut own = shape_in(&Value::Object(rest), root, seen);
            own.take(s);
            s = own;
        }
        return s;
    }
    let mut s = Shape::default();
    let mut nulls = false;
    if let Some(t) = o.get("type") {
        let list: Vec<String> = match t {
            Value::String(t) => vec![t.clone()],
            Value::Array(a) => a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect(),
            _ => Vec::new(),
        };
        nulls |= list.iter().any(|t| t == "null");
        s.types = Some(list.into_iter().filter(|t| t != "null").collect());
    }
    if o.get("nullable").and_then(Value::as_bool) == Some(true) {
        nulls = true;
    }
    let mut values: Option<BTreeSet<String>> = None;
    if let Some(Value::Array(e)) = o.get("enum") {
        let set = values.get_or_insert_with(BTreeSet::new);
        for x in e {
            if x.is_null() {
                nulls = true;
            } else {
                set.insert(js::stringify(x));
            }
        }
    }
    if let Some(c) = o.get("const") {
        if c.is_null() {
            nulls = true;
            values.get_or_insert_with(BTreeSet::new);
        } else {
            values.get_or_insert_with(BTreeSet::new).insert(js::stringify(c));
        }
    }
    s.values = values;
    s.format = o.get("format").and_then(Value::as_str).map(str::to_string);
    if let Some(Value::Object(props)) = o.get("properties") {
        s.properties = Some(props.iter().map(|(k, p)| (k.clone(), shape_in(p, root, seen))).collect());
    }
    if let Some(Value::Array(req)) = o.get("required") {
        s.required = Some(req.iter().filter_map(|r| r.as_str().map(str::to_string)).collect());
    }
    if let Some(items) = o.get("items").filter(|i| i.is_object()) {
        s.items = Some(Box::new(shape_in(items, root, seen)));
    }
    s.write_only = o.get("writeOnly").and_then(Value::as_bool) == Some(true);
    if let Some(Value::Array(all)) = o.get("allOf") {
        for part in all {
            let part = shape_in(part, root, seen);
            s.take(part);
        }
    }
    for key in ["anyOf", "oneOf"] {
        let Some(Value::Array(alts)) = o.get(key) else { continue };
        let alts: Vec<Shape> = alts.iter().map(|a| shape_in(a, root, seen)).collect();
        let (null, rest): (Vec<Shape>, Vec<Shape>) = alts.into_iter().partition(Shape::is_null_only);
        nulls |= !null.is_empty();
        match rest.len() {
            0 => {}
            1 => {
                let mut one = rest.into_iter().next().unwrap_or_default();
                nulls |= one.nullable == Some(true);
                one.nullable = None;
                s.take(one);
            }
            _ => {
                if s.any_of.is_none() {
                    s.any_of = Some(rest);
                }
            }
        }
    }
    if s.types.is_none() && (s.properties.is_some() || s.required.is_some()) {
        s.types = Some(BTreeSet::from(["object".to_string()]));
    }
    if s.types.is_none() && s.items.is_some() {
        s.types = Some(BTreeSet::from(["array".to_string()]));
    }
    if nulls {
        s.nullable = Some(true);
    } else if s.nullable.is_none() && (s.types.is_some() || s.values.is_some() || s.any_of.is_some()) {
        s.nullable = Some(false);
    }
    s
}

fn listed(set: &BTreeSet<String>) -> String {
    if set.is_empty() { "none".to_string() } else { set.iter().cloned().collect::<Vec<_>>().join(", ") }
}

/// a schema's types in words: `{ type: "null" }` is null
fn types(set: &BTreeSet<String>) -> String {
    if set.is_empty() { "null".to_string() } else { listed(set) }
}

/// where the graph and the document differ, in words: only what the graph says is held, and the properties both ways
pub fn compare(graph: &Shape, doc: &Shape, at: &str, out: &mut Vec<String>) {
    if graph.opaque || doc.opaque {
        return;
    }
    if let Some(g) = &graph.types {
        match &doc.types {
            Some(d) if d == g => {}
            Some(d) => out.push(format!("{at} is {} in the graph and {} in the document", types(g), types(d))),
            None => out.push(format!("{at} is {} in the graph, and the document gives it no type", types(g))),
        }
    }
    if let (Some(g), Some(d)) = (graph.nullable, doc.nullable)
        && g != d
    {
        let (yes, no) = if g { ("the graph", "the document") } else { ("the document", "the graph") };
        out.push(format!("{at} may be null in {yes} and not in {no}"));
    }
    if let Some(g) = &graph.values {
        match &doc.values {
            Some(d) if d == g => {}
            Some(d) => {
                out.push(format!("{at} is one of {} in the graph and of {} in the document", listed(g), listed(d)))
            }
            None => out.push(format!("{at} is one of {} in the graph, and the document lists no values", listed(g))),
        }
    }
    if let Some(g) = &graph.format
        && doc.format.as_ref() != Some(g)
    {
        let d = doc.format.as_deref().map_or_else(|| "none".to_string(), |d| format!("format {d}"));
        out.push(format!("{at} has format {g} in the graph and {d} in the document"));
    }
    if let Some(g) = &graph.properties {
        let empty = BTreeMap::new();
        let d = doc.properties.as_ref().unwrap_or(&empty);
        for (name, gp) in g {
            match d.get(name) {
                Some(dp) => compare(gp, dp, &format!("{at}.{name}"), out),
                None => out.push(format!("{at}.{name} is in the graph and not in the document")),
            }
        }
        for name in d.keys().filter(|n| !g.contains_key(*n)) {
            out.push(format!("{at}.{name} is in the document and not in the graph"));
        }
    }
    if let Some(g) = &graph.required {
        let d = doc.required.clone().unwrap_or_default();
        if &d != g {
            out.push(format!("{at} requires {} in the graph and {} in the document", listed(g), listed(&d)));
        }
    }
    if let Some(g) = &graph.items {
        match &doc.items {
            Some(d) => compare(g, d, &format!("{at}[]"), out),
            None => out.push(format!("{at} has items in the graph, and the document gives none")),
        }
    }
    if let Some(g) = &graph.any_of {
        let d = doc.any_of.clone().unwrap_or_default();
        let alike = g.len() == d.len()
            && g.iter().all(|ga| {
                d.iter().any(|da| {
                    let mut diff = Vec::new();
                    compare(ga, da, at, &mut diff);
                    diff.is_empty()
                })
            });
        if !alike {
            out.push(format!("{at} is one of {} schemas in the graph, and the document's are not the same", g.len()));
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the check

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenapiProblem {
    pub rule: &'static str,
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub graph: String,
    pub element: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenapiCheck {
    pub problems: Vec<OpenapiProblem>,
    /// the documents the domains name: under --no-app, how many were not opened
    pub documents: usize,
}

/// each domain under the files that names the app's OpenAPI documents, held to them; `app` is the application's
/// repository root, None under --no-app
pub fn check_openapi(files: &[String], app: Option<&str>) -> OpenapiCheck {
    let mut by_dir: indexmap::IndexMap<String, Vec<String>> = indexmap::IndexMap::new();
    for f in files {
        if schema_kind_of(f) == Some(SchemaKind::Domain) {
            by_dir.entry(dirname(f)).or_default().push(f.clone());
        }
    }
    let mut out = OpenapiCheck::default();
    for (dir, list) in &by_dir {
        let parts: Vec<DomainPart> = in_reading_order(list)
            .into_iter()
            .map(|file| DomainPart { text: sources::read_to_string(&file).unwrap_or_default(), file })
            .collect();
        let merged = merge_domain(&parts);
        let Some(named) = merged.doc.get("openapi").and_then(Value::as_object) else { continue };
        out.documents += named.len();
        let Some(app) = app else { continue };
        let id = merged.id.clone().unwrap_or_else(|| dir.clone());
        let held = Held { parts: &parts, read: parts.iter().map(|p| read_yaml(&p.text).ok()).collect(), id: &id };
        held.check(&merged.doc, named, app, &mut out.problems);
    }
    out
}

/// a domain being held to its documents: its files, each read, and its id
struct Held<'a> {
    parts: &'a [DomainPart],
    read: Vec<Option<Value>>,
    id: &'a str,
}

/// a refusal of an action: its code, its status, and where it is
struct Refusal {
    code: String,
    status: u16,
}

impl Held<'_> {
    /// the file that gives the value at `path`, and its place there; the first file, at its top, when none does
    fn place(&self, path: &[&str]) -> (String, At) {
        for (i, d) in self.read.iter().enumerate() {
            let Some(d) = d else { continue };
            let mut v = Some(d);
            for key in path {
                v = v.and_then(|v| v.get(key));
            }
            if v.is_some() {
                return (self.parts[i].file.clone(), key_at(&self.parts[i].text, path));
            }
        }
        let first = self.parts.first().map(|p| p.file.clone()).unwrap_or_default();
        (first, At { line: 1, column: 1 })
    }

    fn problem(&self, rule: &'static str, path: &[&str], message: String, element: String) -> OpenapiProblem {
        let (file, at) = self.place(path);
        OpenapiProblem {
            rule,
            file,
            line: at.line,
            column: at.column,
            message: format!("{message} (SPEC.md §5)"),
            graph: self.id.to_string(),
            element,
        }
    }

    fn check(&self, doc: &Object, named: &Object, app: &str, out: &mut Vec<OpenapiProblem>) {
        // every document, each read once; a domain one of whose documents cannot be read is held to nothing else
        let mut documents: Vec<(String, Document)> = Vec::new();
        let mut unread = false;
        for (name, path) in named.iter() {
            let Some(path) = path.as_str() else { continue };
            let abs = if is_absolute(path) { path.to_string() } else { join2(app, path) };
            let why = match sources::kind(&abs) {
                None => Err("is not there".to_string()),
                Some(k) if k != Kind::File => Err("is a folder".to_string()),
                Some(_) => match sources::read_to_string(&abs) {
                    Err(_) => Err("cannot be read as text".to_string()),
                    Ok(text) => read_document(&text, path),
                },
            };
            match why {
                Ok(d) => documents.push((name.clone(), d)),
                Err(why) => {
                    unread = true;
                    let message =
                        format!("the OpenAPI document {name}, {path} from the application's repository root, {why}");
                    out.push(self.problem(UNREADABLE, &["openapi", name], message, format!("openapi/{name}")));
                }
            }
        }
        if unread {
            return;
        }
        let names = named.keys().cloned().collect::<Vec<_>>().join(", ");
        let empty = Object::new();
        let actions = doc.get("actions").and_then(Value::as_object).unwrap_or(&empty);
        let graph = Value::Object(doc.clone());
        // the operations each action has: (document, operation index)
        let mut bound: BTreeSet<(usize, usize)> = BTreeSet::new();
        for (name, a) in actions.iter() {
            if !a.is_object() || a.get("serverFn").is_some() {
                continue;
            }
            let Some((method, path)) = a.get_str("route").and_then(route_parts) else { continue };
            let (shape, params) = template(&path);
            let mut found: Vec<(usize, usize)> = Vec::new();
            let mut renamed: Option<(String, String)> = None; // the document and the operation
            for (di, (dname, d)) in documents.iter().enumerate() {
                for (oi, o) in d.operations.iter().enumerate() {
                    if o.method != method {
                        continue;
                    }
                    let (oshape, oparams) = template(&o.address);
                    if oshape != shape {
                        continue;
                    }
                    found.push((di, oi));
                    if oparams != params && renamed.is_none() {
                        renamed = Some((dname.clone(), o.said()));
                    }
                }
            }
            bound.extend(found.iter().copied());
            let route_at = ["actions", name.as_str(), "route"];
            let element = |key: &str| format!("actions/{name}/{key}");
            if let Some(planned) = a.get_str("planned") {
                if let Some(&(di, oi)) = found.first() {
                    let (dname, d) = &documents[di];
                    let message = format!(
                        "the action {name} says it is planned ({planned}), and the document {dname} has its operation, {}: once it is built, take out planned",
                        d.operations[oi].said()
                    );
                    out.push(self.problem(PLANNED_BUILT, &["actions", name, "planned"], message, element("planned")));
                }
                continue;
            }
            if found.is_empty() {
                let expected = a.get_str("operationId").unwrap_or(name);
                let elsewhere = documents.iter().find_map(|(dname, d)| {
                    d.operations
                        .iter()
                        .find(|o| o.operation_id() == Some(expected))
                        .map(|o| format!("; the document {dname} has the operation {expected} at {}", o.said()))
                });
                let same_address: Vec<String> = documents
                    .iter()
                    .flat_map(|(_, d)| d.operations.iter())
                    .filter(|o| template(&o.address).0 == shape)
                    .map(|o| o.method.clone())
                    .collect();
                let methods = if same_address.is_empty() {
                    String::new()
                } else {
                    format!("; they have {path} with {}", same_address.join(", "))
                };
                let message = format!(
                    "the route of {name}, {method} {path}, is no operation of the app's OpenAPI documents ({names}){}{}",
                    elsewhere.unwrap_or_default(),
                    methods
                );
                out.push(self.problem(ROUTE, &route_at, message, element("route")));
                continue;
            }
            if let Some((dname, said)) = renamed {
                let message = format!(
                    "the route of {name}, {method} {path}, is {said} in the document {dname}: its path parameters are named otherwise"
                );
                out.push(self.problem(ROUTE, &route_at, message, element("route")));
            }
            for &(di, oi) in &found {
                let (dname, d) = &documents[di];
                let o = &d.operations[oi];
                self.hold_action(name, a, &graph, dname, d, o, out);
            }
        }
        // the other way: every operation of the documents is the route of an action
        for (di, (dname, d)) in documents.iter().enumerate() {
            for (oi, o) in d.operations.iter().enumerate() {
                if bound.contains(&(di, oi)) {
                    continue;
                }
                let id = o.operation_id().map_or_else(String::new, |id| format!(" (operationId {id})"));
                let message = format!(
                    "the OpenAPI document {dname} has {}{id}, which is the route of no action of {}: write the action, or take the operation out of the code",
                    o.said(),
                    self.id
                );
                out.push(self.problem(UNBOUND, &["openapi", dname], message, format!("openapi/{dname}/{}", o.said())));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn hold_action(
        &self,
        name: &str,
        a: &Value,
        graph: &Value,
        dname: &str,
        d: &Document,
        o: &Operation,
        out: &mut Vec<OpenapiProblem>,
    ) {
        let root = Some(&d.root);
        // a `$ref` of the graph's names a schema of the domain (`#/schemas/<name>`)
        let own_root = Some(graph);
        let route_at = ["actions", name, "route"];
        let element = |key: &str| format!("actions/{name}/{key}");
        let in_doc = format!("{} of the document {dname}", o.said());

        // the operationId
        let expected = a.get_str("operationId").unwrap_or(name);
        if let Some(id) = o.operation_id()
            && id != expected
        {
            let (at, key): (&[&str], &str) = if a.get("operationId").is_some() {
                (&["actions", name, "operationId"], "operationId")
            } else {
                (&route_at, "route")
            };
            let said = if a.get("operationId").is_some() { "the operationId it gives" } else { "its name" };
            let message = format!(
                "the operation of {name}, {in_doc}, has the operationId {id}, and the action's is {expected}, {said}: name the action {id}, or give it operationId: {id}"
            );
            out.push(self.problem(OPERATION_ID, at, message, element(key)));
        }

        // the request body, the query, the success response
        let mut diffs = Vec::new();
        if let Some(body) = a.get("body").filter(|b| b.is_object()) {
            match o.op.get("requestBody").map(|b| deref(&d.root, b)) {
                Some(rb) => {
                    if let Some(s) = media_schema(rb, &[]) {
                        compare(&shape_of(body, own_root), &shape_of(s, root), "body", &mut diffs);
                    }
                }
                None => diffs.push("body: the operation takes no request body".to_string()),
            }
        }
        if let Some(query) = a.get("query").filter(|q| q.is_object()) {
            compare(&shape_of(query, own_root), &self.query_of(d, o), "query", &mut diffs);
        }
        let result = a.get("result").filter(|r| r.is_object());
        let responses = o.op.get_object("responses");
        if let Some(r) = result {
            match success(responses, r) {
                Err(why) => diffs.push(format!("result: {why}")),
                Ok((_, resp)) => {
                    let resp = deref(&d.root, resp);
                    let schema = media_schema(resp, &[]).map(|s| shape_of(s, root));
                    if let Some(entity) = r.get_str("returns") {
                        if let (Some(e), Some(schema)) = (graph.get("entities").and_then(|e| e.get(entity)), &schema) {
                            self.hold_entity(name, entity, e, schema, &in_doc, &mut diffs, out);
                        }
                    } else {
                        let mut own = r.as_object().cloned().unwrap_or_default();
                        for k in ["returns", "redirect", "status"] {
                            own.remove(k);
                        }
                        let g = shape_of(&Value::Object(own), own_root);
                        if g != Shape::default() {
                            match &schema {
                                Some(s) => compare(&g, s, "result", &mut diffs),
                                None => diffs.push("result: the success response has no schema".to_string()),
                            }
                        }
                    }
                }
            }
        }
        if !diffs.is_empty() {
            let n = diffs.len();
            let shown = diffs.iter().take(4).cloned().collect::<Vec<_>>().join("; ");
            let more = if n > 4 { format!("; and {} more", n - 4) } else { String::new() };
            let message = format!("{name} and its operation, {in_doc}, differ: {shown}{more}");
            out.push(self.problem(SCHEMA, &route_at, message, element("route")));
        }

        // the refusals
        let refusals: Vec<Refusal> = a
            .get_object("refusals")
            .map(|rs| {
                rs.iter()
                    .filter_map(|(code, r)| {
                        let status = r.get("status").and_then(Value::as_f64)?;
                        Some(Refusal { code: code.clone(), status: status as u16 })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let empty = Object::new();
        let responses = responses.unwrap_or(&empty);
        let answers = |status: u16| -> bool {
            let range = format!("{}XX", status / 100);
            responses.contains_key(&status.to_string())
                || responses.keys().any(|k| k.eq_ignore_ascii_case(&range))
                || responses.contains_key("default")
        };
        let codes_at = |status: u16| -> BTreeSet<String> {
            responses
                .get(&status.to_string())
                .map(|r| deref(&d.root, r))
                .and_then(|r| media_schema(r, &["application/problem+json"]))
                .map(|s| shape_of(s, root).codes())
                .unwrap_or_default()
        };
        let is = |listed: &str, code: &str| {
            listed == code
                || listed.ends_with(&format!("/{code}"))
                || listed.ends_with(&format!("#{code}"))
                || listed.ends_with(&format!(":{code}"))
        };
        let statuses = responses.keys().cloned().collect::<Vec<_>>().join(", ");
        for r in &refusals {
            let at = ["actions", name, "refusals", r.code.as_str(), "status"];
            let element = format!("actions/{name}/refusals/{}/status", r.code);
            if !answers(r.status) {
                let message = format!(
                    "the refusal {} of {name} has status {}, and its operation, {in_doc}, answers no {} (it answers {statuses})",
                    r.code, r.status, r.status
                );
                out.push(self.problem(REFUSAL, &at, message, element));
                continue;
            }
            let listed = codes_at(r.status);
            if !listed.is_empty() && !listed.iter().any(|c| is(c, &r.code)) {
                let message = format!(
                    "the refusal {} of {name} has status {}, and the {} response of its operation, {in_doc}, lists the codes {}, which do not include it",
                    r.code,
                    r.status,
                    r.status,
                    listed.iter().cloned().collect::<Vec<_>>().join(", ")
                );
                out.push(self.problem(REFUSAL, &at, message, element));
            }
        }
        let statuses_given: BTreeSet<u16> = refusals.iter().map(|r| r.status).collect();
        for status in &statuses_given {
            for c in codes_at(*status) {
                if !refusals.iter().any(|r| r.status == *status && is(&c, &r.code)) {
                    let message = format!(
                        "the {status} response of the operation of {name}, {in_doc}, lists the code {c}, and no refusal of {name} with status {status} is it"
                    );
                    out.push(self.problem(REFUSAL, &route_at, message, element("route")));
                }
            }
        }
        for key in responses.keys() {
            let Ok(status) = key.parse::<u16>() else { continue };
            if !(400..500).contains(&status) || statuses_given.contains(&status) {
                continue;
            }
            let fastapi = if status == 422 {
                " (FastAPI gives 422 to every operation that takes input: write it as a refusal)"
            } else {
                ""
            };
            let message = format!(
                "the operation of {name}, {in_doc}, answers {status}, and no refusal of {name} has status {status}{fastapi}"
            );
            out.push(self.problem(REFUSAL, &route_at, message, element("route")));
        }

        // the security requirement
        let security = o.op.get("security").or_else(|| d.root.get("security"));
        let schemes: Vec<String> = security
            .and_then(Value::as_array)
            .map(|reqs| {
                reqs.iter()
                    .filter_map(Value::as_object)
                    .map(|r| r.keys().cloned().collect::<Vec<_>>().join(" and "))
                    .collect()
            })
            .unwrap_or_default();
        let required = !schemes.is_empty() && schemes.iter().all(|s| !s.is_empty());
        match a.get_str("needs") {
            Some(needs) if !required => {
                let how = if schemes.is_empty() {
                    "has no security requirement"
                } else {
                    "may be called with nothing ({} in its security)"
                };
                let message = format!("{name} needs {needs}, and its operation, {in_doc}, {how}");
                out.push(self.problem(SECURITY, &["actions", name, "needs"], message, element("needs")));
            }
            None if required => {
                let message = format!(
                    "the operation of {name}, {in_doc}, requires {}, and {name} needs nothing: give it needs",
                    schemes.join(" or ")
                );
                out.push(self.problem(SECURITY, &route_at, message, element("route")));
            }
            _ => {}
        }
    }

    /// the success response held to the entity the action returns: each of its fields a field of the entity, of the
    /// same schema, and none of them a credential
    #[allow(clippy::too_many_arguments)]
    fn hold_entity(
        &self,
        name: &str,
        entity: &str,
        e: &Value,
        resp: &Shape,
        in_doc: &str,
        diffs: &mut Vec<String>,
        out: &mut Vec<OpenapiProblem>,
    ) {
        if resp.opaque {
            return;
        }
        let object = BTreeSet::from(["object".to_string()]);
        if let Some(t) = &resp.types
            && t != &object
        {
            diffs.push(format!("result is {} in the document, and the graph returns one {entity}", types(t)));
            return;
        }
        let Some(props) = &resp.properties else { return };
        let empty = Object::new();
        let fields = e.get_object("fields").unwrap_or(&empty);
        for (field, p) in props {
            let Some(f) = fields.get(field) else {
                diffs.push(format!("result.{field} is in the document and is no field of {entity}"));
                continue;
            };
            compare(&shape_of(f, None), p, &format!("result.{field}"), diffs);
            if f.get_str("sensitivity") == Some("credential") && !p.write_only {
                let message = format!(
                    "the operation of {name}, {in_doc}, gives {field} in its success response, a field of {entity} with sensitivity: credential: a secret never leaves the server (mark it writeOnly, or leave it out)"
                );
                out.push(self.problem(
                    CREDENTIAL,
                    &["actions", name, "result", "returns"],
                    message,
                    format!("actions/{name}/result/returns"),
                ));
            }
        }
    }

    /// the query parameters of an operation, as the object of them a graph's `query` is
    fn query_of(&self, d: &Document, o: &Operation) -> Shape {
        let mut params: Vec<&Value> = Vec::new();
        let own = o.op.get_array("parameters").map(Vec::as_slice).unwrap_or(&[]);
        for p in o.shared.iter().chain(own.iter()) {
            let p = deref(&d.root, p);
            if p.get_str("in") != Some("query") {
                continue;
            }
            let name = p.get_str("name");
            params.retain(|q| q.get_str("name") != name); // the operation's own over the path item's
            params.push(p);
        }
        let mut props = BTreeMap::new();
        let mut required = BTreeSet::new();
        for p in params {
            let Some(name) = p.get_str("name") else { continue };
            let schema = p.get("schema").or_else(|| media_schema(p, &[]));
            props.insert(name.to_string(), schema.map(|s| shape_of(s, Some(&d.root))).unwrap_or_default());
            if p.get("required").and_then(Value::as_bool) == Some(true) {
                required.insert(name.to_string());
            }
        }
        Shape {
            types: Some(BTreeSet::from(["object".to_string()])),
            nullable: Some(false),
            properties: Some(props),
            required: Some(required),
            ..Shape::default()
        }
    }
}

/// the schema of a request body, a response or a parameter: of its first media type among `first`, else JSON, else
/// any JSON, else a form, else the first it gives
fn media_schema<'a>(v: &'a Value, first: &[&str]) -> Option<&'a Value> {
    let content = v.get_object("content")?;
    let pick = first
        .iter()
        .find_map(|m| content.get(m))
        .or_else(|| content.get("application/json"))
        .or_else(|| content.iter().find(|(k, _)| k.contains("json")).map(|(_, v)| v))
        .or_else(|| content.get("application/x-www-form-urlencoded"))
        .or_else(|| content.get("multipart/form-data"))
        .or_else(|| content.values().next())?;
    pick.get("schema")
}

/// the success response of an operation: of the result's `status`, else a 3xx for its `redirect`, else the first 2xx
fn success<'a>(responses: Option<&'a Object>, result: &Value) -> Result<(String, &'a Value), String> {
    let empty_keys = || "none".to_string();
    let Some(responses) = responses else { return Err("the operation gives no responses".to_string()) };
    let keys = || {
        let k = responses.keys().cloned().collect::<Vec<_>>().join(", ");
        if k.is_empty() { empty_keys() } else { k }
    };
    if let Some(status) = result.get("status").and_then(Value::as_f64) {
        let status = status as u16;
        let range = format!("{}XX", status / 100);
        return responses
            .iter()
            .find(|(k, _)| **k == status.to_string() || k.eq_ignore_ascii_case(&range))
            .map(|(k, v)| (k.clone(), v))
            .ok_or_else(|| format!("status {status} in the graph, and the operation answers {}", keys()));
    }
    let class = if result.get("redirect").is_some() { '3' } else { '2' };
    responses
        .iter()
        .find(|(k, _)| k.starts_with(class))
        .map(|(k, v)| (k.clone(), v))
        .ok_or_else(|| format!("the operation gives no {class}xx response (it answers {})", keys()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yaml(text: &str) -> Value {
        read_yaml(text).expect("the YAML reads")
    }

    #[test]
    fn a_route_and_an_address_are_matched_by_their_shape() {
        assert_eq!(route_parts("post /v1/payments/:id?x=1"), Some(("POST".into(), "/v1/payments/{id}".into())));
        assert_eq!(template("/v1/payments/{payment_id}/refunds/{n}.json").0, "/v1/payments/{}/refunds/{}.json");
        assert_eq!(template("/v1/payments/{payment_id}").1, vec!["payment_id".to_string()]);
    }

    #[test]
    fn the_server_path_comes_before_every_key() {
        for (servers, want) in [
            ("", ""),
            ("servers: [{ url: / }]", ""),
            ("servers: [{ url: https://pay.example/api/ }]", "/api"),
            ("servers: [{ url: /api/v1 }]", "/api/v1"),
            (
                "servers: [{ url: 'https://{host}/{base}', variables: { host: { default: x }, base: { default: v2 } } }]",
                "/v2",
            ),
        ] {
            let text = format!("openapi: 3.1.0\n{servers}\npaths:\n  /p: {{ get: {{}} }}\n");
            let d = read_document(&text, "a.yaml").expect("it reads");
            assert_eq!(d.operations[0].address, format!("{want}/p"), "{servers}");
        }
    }

    #[test]
    fn only_openapi_3_0_and_3_1_are_read() {
        assert!(read_document("{\"openapi\": \"3.0.3\", \"paths\": {}}", "a.json").is_ok());
        assert!(read_document("{\"swagger\": \"2.0\"}", "a.json").unwrap_err().contains("Swagger 2.0"));
        assert!(read_document("{\"openapi\": \"3.2.0\"}", "a.json").unwrap_err().contains("3.2.0"));
        assert!(read_document("{", "a.json").unwrap_err().starts_with("is not JSON"));
    }

    #[test]
    fn null_is_said_three_ways() {
        let graph = shape_of(&yaml("{ type: [string, 'null'], format: date-time }"), None);
        let pydantic =
            shape_of(&yaml("{ anyOf: [{ type: string, format: date-time }, { type: 'null' }], title: At }"), None);
        let nest = shape_of(&yaml("{ type: string, format: date-time, nullable: true }"), None);
        for doc in [&pydantic, &nest] {
            let mut diffs = Vec::new();
            compare(&graph, doc, "at", &mut diffs);
            assert_eq!(diffs, Vec::<String>::new());
        }
        let not_null = shape_of(&yaml("{ type: string, format: date-time }"), None);
        let mut diffs = Vec::new();
        compare(&graph, &not_null, "at", &mut diffs);
        assert_eq!(diffs, vec!["at may be null in the graph and not in the document".to_string()]);
        let mut diffs = Vec::new();
        compare(&shape_of(&yaml("{ enum: [a, b, null] }"), None), &pydantic, "e", &mut diffs);
        assert_eq!(diffs, vec!["e is one of \"a\", \"b\" in the graph, and the document lists no values".to_string()]);
    }

    #[test]
    fn refs_are_read_and_a_cycle_is_opaque() {
        let root = yaml(
            "components: { schemas: { Node: { type: object, properties: { next: { $ref: '#/components/schemas/Node' }, n: { type: integer } } } } }",
        );
        let s = shape_of(&yaml("{ $ref: '#/components/schemas/Node' }"), Some(&root));
        let props = s.properties.expect("its properties");
        assert_eq!(props["n"].types, Some(BTreeSet::from(["integer".to_string()])));
        assert!(props["next"].opaque);
        assert!(shape_of(&yaml("{ $ref: 'other.json#/x' }"), Some(&root)).opaque);
    }

    #[test]
    fn only_what_the_graph_says_is_held_and_the_properties_both_ways() {
        let graph = shape_of(
            &yaml(
                "{ type: object, required: [amount], properties: { amount: { type: integer }, note: { type: string } } }",
            ),
            None,
        );
        let doc = shape_of(
            &yaml(
                "{ type: object, title: Pay, required: [amount], properties: { amount: { type: number, format: double }, currency: { type: string } } }",
            ),
            None,
        );
        let mut diffs = Vec::new();
        compare(&graph, &doc, "body", &mut diffs);
        assert_eq!(
            diffs,
            vec![
                "body.amount is integer in the graph and number in the document".to_string(),
                "body.note is in the graph and not in the document".to_string(),
                "body.currency is in the document and not in the graph".to_string(),
            ]
        );
    }

    #[test]
    fn a_problem_lists_its_codes_in_type_or_code() {
        let s = shape_of(
            &yaml(
                "{ oneOf: [{ properties: { type: { const: 'https://e.example/AMOUNT_INVALID' } } }, { properties: { code: { enum: [LIMIT] } } }] }",
            ),
            None,
        );
        assert_eq!(s.codes(), BTreeSet::from(["LIMIT".to_string(), "https://e.example/AMOUNT_INVALID".to_string()]));
    }
}
