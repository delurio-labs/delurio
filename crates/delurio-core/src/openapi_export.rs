//! A domain written out as an OpenAPI 3.1 document (SPEC.md §5, Written out): `delurio openapi <domain folder>`. Every
//! route that is not planned is an operation, every entity a schema of `components.schemas`, every refusal with a status
//! one more response, RFC 9457 problem details whose `type` lists the codes. The same domain gives the same bytes, and
//! the document so written binds back with nothing to report (openapi.rs). What has no OpenAPI counterpart is left out:
//! server functions, steps inside the service, planned actions, policies, side effects, invariants and a refusal's
//! redirect.

use std::collections::BTreeMap;

use crate::domain::{DomainPart, in_reading_order, is_domain_text, may_be_domain, merge_domain};
use crate::js::{self, Object, Value};
use crate::nodepath::{basename, join2};
use crate::openapi::{route_parts, template};
use crate::yaml::read_yaml;

pub const OPENAPI_USAGE: &str = "  delurio openapi <domain folder> [--output <file>]
    writes the domain, all its files read as one, as an OpenAPI 3.1 document (JSON) on stdout or to the file: every
    route that is not planned an operation, every entity a schema; the same domain gives the same bytes";

/// delurio's keywords on a schema, written as `x-delurio-<keyword>` (SPEC.md §5), and the words of a capture
const OWN: [&str; 11] = [
    "key",
    "references",
    "unique",
    "sensitivity",
    "lifecycle",
    "owner",
    "editableBy",
    "matching",
    "opaque",
    "note",
    "planned",
];
/// the keywords whose value is a schema, and those whose value is a list or a map of schemas
const ONE: [&str; 5] = ["items", "additionalProperties", "not", "contains", "propertyNames"];
const LIST: [&str; 4] = ["allOf", "anyOf", "oneOf", "prefixItems"];
const MAP: [&str; 3] = ["properties", "patternProperties", "$defs"];

fn obj<const K: usize>(entries: [(&str, Value); K]) -> Value {
    let mut o = Object::new();
    for (k, v) in entries {
        o.insert(k, v);
    }
    Value::Object(o)
}

fn s(text: &str) -> Value {
    Value::String(text.to_string())
}

/// a schema of the graph as OpenAPI writes it: delurio's keywords as `x-delurio-<keyword>`, and a credential
/// `writeOnly`, so that no response gives it
fn schema(v: &Value) -> Value {
    let Value::Object(o) = v else { return v.clone() };
    let mut out = Object::new();
    for (k, x) in o.iter() {
        // where the value is stored is nobody's who calls the API
        if k == "column" {
            continue;
        }
        if OWN.contains(&k.as_str()) {
            out.insert(format!("x-delurio-{k}"), x.clone());
        } else if ONE.contains(&k.as_str()) {
            out.insert(k.clone(), schema(x));
        } else if let (true, Value::Array(a)) = (LIST.contains(&k.as_str()), x) {
            out.insert(k.clone(), Value::Array(a.iter().map(schema).collect()));
        } else if let (true, Value::Object(m)) = (MAP.contains(&k.as_str()), x) {
            let mut each = Object::new();
            for (name, y) in m.iter() {
                each.insert(name.clone(), schema(y));
            }
            out.insert(k.clone(), Value::Object(each));
        } else {
            out.insert(k.clone(), x.clone());
        }
    }
    if v.get_str("sensitivity") == Some("credential") {
        out.insert("writeOnly", Value::Bool(true));
    }
    Value::Object(out)
}

/// a schema of the domain (`schemas.<name>`) that a `$ref` names, and what it is called in `components.schemas`: its own
/// name, or `<name>Schema` where an entity has that one
fn taken<'a>(r: &'a str, entities: &Object) -> Option<(String, String, &'a str)> {
    let named = r.strip_prefix("#/schemas/")?;
    let (first, rest) = named.find('/').map_or((named, ""), |at| named.split_at(at));
    let name = first.replace("~1", "/").replace("~0", "~");
    let called = if entities.contains_key(&name) { format!("{name}Schema") } else { name.clone() };
    Some((name, called, rest))
}

/// every `$ref` to a schema of the domain, made one to `components.schemas`; `used` gets the names they take
fn pointed(v: &mut Value, entities: &Object, used: &mut Vec<String>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                if k == "$ref"
                    && let Some((name, called, rest)) = x.as_str().and_then(|r| taken(r, entities))
                {
                    *x = s(&format!("#/components/schemas/{called}{rest}"));
                    if !used.contains(&name) {
                        used.push(name);
                    }
                } else {
                    pointed(x, entities, used);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| pointed(x, entities, used)),
        _ => {}
    }
}

/// an entity as the JSON Schema it is: `{ type: object, properties: <fields>, required: <required> }`
fn entity_schema(e: &Value) -> Value {
    let mut o = Object::new();
    for k in ["title", "description"] {
        if let Some(x) = e.get(k) {
            o.insert(k, x.clone());
        }
    }
    o.insert("type", s("object"));
    if let Some(Value::Object(fields)) = e.get("fields") {
        let mut props = Object::new();
        for (name, f) in fields.iter() {
            props.insert(name.clone(), schema(f));
        }
        o.insert("properties", Value::Object(props));
    }
    if let Some(r) = e.get("required") {
        o.insert("required", r.clone());
    }
    if let Some(x) = e.get("examples") {
        o.insert("examples", x.clone());
    }
    for k in ["key", "lifecycle"] {
        if let Some(x) = e.get(k) {
            o.insert(format!("x-delurio-{k}"), x.clone());
        }
    }
    Value::Object(o)
}

/// RFC 9457 problem details whose `type` is one of the codes
fn problem(codes: &[String], bodies: Vec<Value>) -> Value {
    let props = obj([
        ("type", obj([("type", s("string")), ("enum", Value::Array(codes.iter().map(|c| s(c)).collect()))])),
        ("title", obj([("type", s("string"))])),
        ("status", obj([("type", s("integer"))])),
        ("detail", obj([("type", s("string"))])),
        ("instance", obj([("type", s("string"))])),
    ]);
    let base = obj([("type", s("object")), ("required", Value::Array(vec![s("type")])), ("properties", props)]);
    if bodies.is_empty() {
        return base;
    }
    let mut all = vec![base];
    all.extend(bodies.iter().map(schema));
    obj([("allOf", Value::Array(all))])
}

fn problem_response(codes: &[String], bodies: Vec<Value>) -> Value {
    let content = obj([("application/problem+json", obj([("schema", problem(codes, bodies))]))]);
    obj([("description", s(&codes.join(", "))), ("content", content)])
}

/// the domain, all its files read as one, as an OpenAPI 3.1 document
pub fn export(doc: &Object, id: &str) -> Value {
    let empty = Object::new();
    let entities = doc.get("entities").and_then(Value::as_object).unwrap_or(&empty);
    let actions = doc.get("actions").and_then(Value::as_object).unwrap_or(&empty);
    let named = doc.get("schemas").and_then(Value::as_object).unwrap_or(&empty);
    let mut info = Object::new();
    info.insert("title", doc.get("title").cloned().unwrap_or_else(|| s(id)));
    if let Some(summary) = doc.get("summary") {
        info.insert("summary", summary.clone());
    }
    info.insert("version", s("0"));

    let mut paths = Object::new();
    let mut schemes: Vec<(String, String)> = Vec::new(); // a scheme's name, and the needs it stands for
    for (name, a) in actions.iter() {
        if !a.is_object() || a.get("serverFn").is_some() || a.get("planned").is_some() {
            continue;
        }
        let Some((method, path)) = a.get_str("route").and_then(route_parts) else { continue };
        let mut op = Object::new();
        op.insert("operationId", s(a.get_str("operationId").unwrap_or(name)));
        for k in ["summary", "description"] {
            if let Some(x) = a.get(k) {
                op.insert(k, x.clone());
            }
        }
        let mut params = Vec::new();
        for p in template(&path).1 {
            params.push(obj([
                ("name", s(&p)),
                ("in", s("path")),
                ("required", Value::Bool(true)),
                ("schema", obj([("type", s("string"))])),
            ]));
        }
        // the parameters of a query that takes a schema of the domain are that schema's
        let query = a.get("query").map(|q| match q.get_str("$ref").and_then(|r| taken(r, &empty)) {
            Some((name, _, "")) => named.get(&name).unwrap_or(q),
            _ => q,
        });
        if let Some(Value::Object(props)) = query.and_then(|q| q.get("properties")) {
            let required = query.and_then(|q| q.get_array("required")).cloned().unwrap_or_default();
            for (p, x) in props.iter() {
                let req = required.iter().any(|r| r.as_str() == Some(p));
                params.push(obj([
                    ("name", s(p)),
                    ("in", s("query")),
                    ("required", Value::Bool(req)),
                    ("schema", schema(x)),
                ]));
            }
        }
        if !params.is_empty() {
            op.insert("parameters", Value::Array(params));
        }
        if let Some(body) = a.get("body").filter(|b| b.is_object()) {
            let content = obj([("application/json", obj([("schema", schema(body))]))]);
            op.insert("requestBody", obj([("required", Value::Bool(true)), ("content", content)]));
        }

        let mut responses = Object::new();
        let result = a.get("result").filter(|r| r.is_object());
        let redirect = result.and_then(|r| r.get_str("redirect"));
        let status = result
            .and_then(|r| r.get("status"))
            .and_then(Value::as_f64)
            .map_or(if redirect.is_some() { 303 } else { 200 }, |n| n as u16);
        let mut ok = Object::new();
        let words = match (result.and_then(|r| r.get_str("returns")), redirect) {
            (Some(e), _) => format!("The {e}"),
            (None, Some(r)) => format!("Redirects: {r}"),
            (None, None) => "Done".to_string(),
        };
        ok.insert("description", s(&words));
        if redirect.is_some() {
            ok.insert("headers", obj([("Location", obj([("schema", obj([("type", s("string"))]))]))]));
        }
        if let Some(r) = result {
            let body = match r.get_str("returns") {
                Some(e) if entities.contains_key(e) => Some(obj([("$ref", s(&format!("#/components/schemas/{e}")))])),
                Some(_) => None,
                None => {
                    let mut own = r.as_object().cloned().unwrap_or_default();
                    for k in ["redirect", "status"] {
                        own.remove(k);
                    }
                    (!own.is_empty()).then(|| schema(&Value::Object(own)))
                }
            };
            if let Some(body) = body {
                ok.insert("content", obj([("application/json", obj([("schema", body)]))]));
            }
        }
        responses.insert(status.to_string(), Value::Object(ok));
        let mut by_status: BTreeMap<u16, (Vec<String>, Vec<Value>)> = BTreeMap::new();
        let mut unstated: (Vec<String>, Vec<Value>) = (Vec::new(), Vec::new());
        if let Some(rs) = a.get_object("refusals") {
            for (code, r) in rs.iter() {
                let at = match r.get("status").and_then(Value::as_f64) {
                    Some(n) => by_status.entry(n as u16).or_default(),
                    None => &mut unstated,
                };
                at.0.push(code.clone());
                if let Some(b) = r.get("body").filter(|b| b.is_object()) {
                    at.1.push(b.clone());
                }
            }
        }
        for (status, (codes, bodies)) in by_status {
            if !responses.contains_key(&status.to_string()) {
                responses.insert(status.to_string(), problem_response(&codes, bodies));
            }
        }
        if !unstated.0.is_empty() {
            responses.insert("default", problem_response(&unstated.0, unstated.1));
        }
        op.insert("responses", Value::Object(responses));
        let security = match a.get_str("needs") {
            Some(needs) => {
                let name = scheme_name(needs, &mut schemes);
                vec![obj([(name.as_str(), Value::Array(Vec::new()))])]
            }
            None => Vec::new(),
        };
        op.insert("security", Value::Array(security));
        let item = paths.get_mut(&path).and_then(Value::as_object_mut);
        match item {
            Some(item) => {
                let m = method.to_lowercase();
                if !item.contains_key(&m) {
                    item.insert(m, Value::Object(op));
                }
            }
            None => {
                let mut item = Object::new();
                item.insert(method.to_lowercase(), Value::Object(op));
                paths.insert(path, Value::Object(item));
            }
        }
    }

    let mut components = Object::new();
    let mut schemas = Object::new();
    if !entities.is_empty() {
        for (name, e) in entities.iter() {
            if e.get("planned").is_some() {
                continue;
            }
            schemas.insert(name.clone(), entity_schema(e));
        }
    }
    // the domain's own schemas that something above takes, and those they take
    let (mut all, mut used) = (Value::Object(schemas), Vec::new());
    let mut operations = Value::Object(paths);
    pointed(&mut all, entities, &mut used);
    pointed(&mut operations, entities, &mut used);
    let mut at = 0;
    while let Some(name) = used.get(at).cloned() {
        at += 1;
        let Some(own) = named.get(&name) else { continue };
        let mut own = schema(own);
        if let Value::Object(o) = &mut own {
            // where the code declares it (§9)
            o.remove("source");
        }
        pointed(&mut own, entities, &mut used);
        let called = if entities.contains_key(&name) { format!("{name}Schema") } else { name };
        if let Value::Object(schemas) = &mut all {
            schemas.insert(called, own);
        }
    }
    if all.as_object().is_some_and(|o| !o.is_empty()) || !entities.is_empty() {
        components.insert("schemas", all);
    }
    if !schemes.is_empty() {
        let mut each = Object::new();
        for (name, needs) in &schemes {
            let words = format!(
                "What the action needs (delurio's needs): {needs}. The graph does not say how the app takes it"
            );
            each.insert(name.clone(), obj([("type", s("http")), ("scheme", s("bearer")), ("description", s(&words))]));
        }
        components.insert("securitySchemes", Value::Object(each));
    }
    let mut root = Object::new();
    root.insert("openapi", s("3.1.0"));
    root.insert("info", Value::Object(info));
    root.insert("paths", operations);
    if !components.is_empty() {
        root.insert("components", Value::Object(components));
    }
    Value::Object(root)
}

/// the name of the security scheme a `needs` stands for: the word itself when OpenAPI takes it as a name
/// (`^[a-zA-Z0-9._-]+$`), else its words made one, each other character a `-`, and a number after a name taken
fn scheme_name(needs: &str, schemes: &mut Vec<(String, String)>) -> String {
    if let Some((name, _)) = schemes.iter().find(|(_, n)| n == needs) {
        return name.clone();
    }
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    let base = if !needs.is_empty() && needs.chars().all(ok) {
        needs.to_string()
    } else {
        let mut slug = String::new();
        for c in needs.chars() {
            let c = if ok(c) { c } else { '-' };
            if !(c == '-' && slug.ends_with('-')) {
                slug.push(c);
            }
        }
        let slug: String = slug.trim_matches('-').chars().take(48).collect();
        let slug = slug.trim_end_matches('-').to_string();
        if slug.is_empty() { "needs".to_string() } else { slug }
    };
    let mut name = base.clone();
    let mut n = 1;
    while schemes.iter().any(|(taken, _)| *taken == name) {
        n += 1;
        name = format!("{base}-{n}");
    }
    schemes.push((name.clone(), needs.to_string()));
    name
}

/// `delurio openapi <domain folder> [--output <file>]`: the exit code
pub fn openapi_main(args: &[String]) -> i32 {
    let output = args.iter().position(|a| a == "--output").and_then(|i| args.get(i + 1));
    let dirs: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| !a.starts_with("--") && !(*i > 0 && args[i - 1] == "--output"))
        .map(|(_, a)| a)
        .collect();
    if let Some(unknown) = args.iter().find(|a| a.starts_with("--") && *a != "--output") {
        eprintln!("unknown option {unknown}\nusage:\n{OPENAPI_USAGE}");
        return 1;
    }
    let [dir] = dirs.as_slice() else {
        eprintln!("usage:\n{OPENAPI_USAGE}");
        return 1;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        eprintln!("{dir} is not a folder\nusage:\n{OPENAPI_USAGE}");
        return 1;
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| may_be_domain(n))
        .map(|n| join2(dir, &n))
        .collect();
    js::sort_utf16(&mut names);
    let mut parts = Vec::new();
    for file in in_reading_order(&names) {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        if !is_domain_text(&text) {
            continue;
        }
        if let Err(e) = read_yaml(&text) {
            eprintln!("{file}: {}", e.first_line());
            return 1;
        }
        parts.push(DomainPart { file, text });
    }
    if parts.is_empty() {
        eprintln!("{dir} has no domain file (kind: domain)\nusage:\n{OPENAPI_USAGE}");
        return 1;
    }
    let merged = merge_domain(&parts);
    if !merged.problems.is_empty() {
        for p in &merged.problems {
            eprintln!("{}:{}:{}: error: {} [{}]", p.file, p.line, p.column, p.message, p.rule.as_str());
        }
        return 1;
    }
    let id = merged.id.clone().unwrap_or_else(|| basename(dir));
    let text = format!("{}\n", js::stringify_pretty(&export(&merged.doc, &id), 2));
    match output {
        Some(o) => {
            if let Err(e) = std::fs::write(o, text) {
                eprintln!("error: {o}: {e}");
                return 1;
            }
        }
        None => {
            use std::io::Write;
            let mut stdout = std::io::stdout().lock();
            let _ = stdout.write_all(text.as_bytes());
            let _ = stdout.flush();
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schemas_something_takes_are_components() {
        let doc = read_yaml(
            r##"
entities:
  Note: { fields: { id: { type: string, column: { name: id, type: text } }, tag: { $ref: "#/schemas/Tag" } } }
schemas:
  Note: { type: object, properties: { by: { $ref: "#/schemas/By/$defs/Id" } }, source: api/note.ts }
  By: { $defs: { Id: { type: string } } }
  Tag: { type: string }
  Page: { type: object, required: [at], properties: { at: { type: integer } } }
  Unused: { type: string }
actions:
  make: { route: POST /notes, body: { $ref: "#/schemas/Note" }, result: { returns: Note } }
  list: { route: GET /notes, query: { $ref: "#/schemas/Page" } }
"##,
        )
        .unwrap();
        let out = export(doc.as_object().unwrap(), "x");
        let schemas = out.get("components").and_then(|c| c.get("schemas")).unwrap();
        assert_eq!(
            js::stringify(schemas),
            r##"{"Note":{"type":"object","properties":{"id":{"type":"string"},"tag":{"$ref":"#/components/schemas/Tag"}}},"Tag":{"type":"string"},"NoteSchema":{"type":"object","properties":{"by":{"$ref":"#/components/schemas/By/$defs/Id"}}},"By":{"$defs":{"Id":{"type":"string"}}}}"##
        );
        let said = js::stringify(out.get("paths").unwrap());
        assert!(said.contains(r##""schema":{"$ref":"#/components/schemas/NoteSchema"}"##), "{said}");
        assert!(
            said.contains(r#""parameters":[{"name":"at","in":"query","required":true,"schema":{"type":"integer"}}]"#),
            "{said}"
        );
    }

    #[test]
    fn a_needs_in_words_is_made_a_scheme_name() {
        let mut schemes = Vec::new();
        assert_eq!(scheme_name("session", &mut schemes), "session");
        assert_eq!(
            scheme_name("course.view on the course, then the caller's own rows", &mut schemes),
            "course.view-on-the-course-then-the-caller-s-own"
        );
        assert_eq!(
            scheme_name("course.view on the course; then the caller's own rows", &mut schemes),
            "course.view-on-the-course-then-the-caller-s-own-2"
        );
        assert_eq!(scheme_name("session", &mut schemes), "session");
        assert_eq!(scheme_name("¿?", &mut schemes), "needs");
        assert_eq!(schemes.len(), 4);
        let long = scheme_name(&"a b ".repeat(40), &mut schemes);
        assert!(long.len() <= 48 && !long.ends_with('-'), "{long}");
    }
}
