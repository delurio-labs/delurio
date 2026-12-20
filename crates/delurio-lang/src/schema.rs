//! What a file's schema allows at a place (the desktop editor's plan, §5.1: completion offers "keys the schema allows
//! at the place"): the schemas of schemas/ that hold at a path of keys of a file of a kind, as `delurio check` holds
//! the file to them, read as they are written: through `$ref`, `allOf`, `anyOf`, `oneOf` and `if`, into `properties`,
//! `patternProperties`, `additionalProperties`, `prefixItems` and `items`. From them, the keys a map there may have,
//! with their words, and the values a scalar there may be (`enum`, `const`, true and false).
//!
//! An `if` is read against the file's value at its place when that is known: a node of `type: text` is not offered
//! `initialFocus`, which its schema keeps to a page, and a node that names its `native` control is not offered
//! `role`. Where the value is not known, or the `if` asks what this reader does not read, both of its branches are
//! offered and neither forbids a key; so are the branches of an `anyOf` and a `oneOf`.

use delurio_core::js::Value;
use delurio_core::schemas::{self, SchemaKind};

use crate::index::Step;

/// a schema that holds at a place, and whether it holds for certain there (it is not one branch of several, nor the
/// branch of an `if` this reader could not tell)
pub(crate) type Held = (&'static Value, bool);

/// how deep `$ref`s and subschemas are followed: the schemas refer to themselves nowhere deeper
const DEPTH: usize = 24;

/// what a value of a key is shaped as, as its schema says: a map or a list goes on the lines below the key
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Map,
    List,
    Scalar,
    /// the schema allows more than one, or does not say
    Any,
}

/// a key a map may have where it is
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyAllowed {
    pub name: String,
    /// its schema's `description`
    pub description: Option<String>,
    /// whether a schema that holds for certain requires it
    pub required: bool,
    pub shape: Shape,
}

/// the schemas that hold at a path of keys of a file of a kind: `data[i]`, when known, is the file's value at the
/// path's first `i` steps (the root's at 0), which an `if` there is read against; `undecided` is set when an `if` met
/// a level whose value is not known
pub(crate) fn at(kind: SchemaKind, path: &[Step], data: &[Option<&Value>], undecided: &mut bool) -> Vec<Held> {
    let root = schemas::root(kind);
    let mut here = Vec::new();
    let mut walk = Walk { root, undecided: false };
    walk.expand(root, data.first().copied().flatten(), true, &mut here, 0);
    for (i, step) in path.iter().enumerate() {
        let mut next = Vec::new();
        for (s, sure) in children(kind, &here, step) {
            walk.expand(s, data.get(i + 1).copied().flatten(), sure, &mut next, 0);
        }
        here = next;
    }
    *undecided |= walk.undecided;
    here
}

/// the keys a map where the schemas hold may have, in the order the schemas give them, each once; a key a schema
/// that holds for certain gives as `false` is not one
pub(crate) fn keys(kind: SchemaKind, held: &[Held]) -> Vec<KeyAllowed> {
    let root = schemas::root(kind);
    let forbidden = |name: &str| {
        held.iter().any(|(s, sure)| *sure && s.get_object("properties").and_then(|p| p.get(name)) == Some(&FALSE))
    };
    let required = |name: &str| {
        held.iter().any(|(s, sure)| {
            *sure && s.get_array("required").is_some_and(|r| r.iter().any(|k| k.as_str() == Some(name)))
        })
    };
    let mut out: Vec<KeyAllowed> = Vec::new();
    for (s, _) in held {
        let Some(props) = s.get_object("properties") else { continue };
        for (name, p) in props.iter() {
            if *p == FALSE || out.iter().any(|k| k.name == *name) || forbidden(name) {
                continue;
            }
            // the words of a key are its own, else its schema's, where the schemas that hold give them first
            let description = held
                .iter()
                .filter_map(|(s, _)| s.get_object("properties")?.get(name))
                .find_map(|p| description(root, p));
            out.push(KeyAllowed { name: name.clone(), description, required: required(name), shape: shape(root, p) });
        }
    }
    out
}

/// the values a scalar where the schemas hold may be, each once: an `enum`'s, a `const`, true and false for a
/// boolean; with the words of the schema that gives them
pub(crate) fn values(kind: SchemaKind, held: &[Held]) -> Vec<(Value, Option<String>)> {
    let root = schemas::root(kind);
    let mut out: Vec<(Value, Option<String>)> = Vec::new();
    let mut add = |v: &Value, s: &'static Value| {
        if matches!(v, Value::String(_) | Value::Number(_) | Value::Bool(_)) && !out.iter().any(|(x, _)| x == v) {
            out.push((v.clone(), description(root, s)));
        }
    };
    for (s, _) in held {
        for v in s.get_array("enum").into_iter().flatten() {
            add(v, s);
        }
        if let Some(v) = s.get("const") {
            add(v, s);
        }
        if types(s).contains(&"boolean") {
            add(&Value::Bool(true), s);
            add(&Value::Bool(false), s);
        }
    }
    out
}

/// the words of the schemas that hold: the first `description` among them
pub(crate) fn words(kind: SchemaKind, held: &[Held]) -> Option<String> {
    let root = schemas::root(kind);
    held.iter().find_map(|(s, _)| description(root, s))
}

const FALSE: Value = Value::Bool(false);

/// whether a name may be given at a path of keys of a file of a kind, as the schemas that hold there for certain say:
/// as a key of the map at the path (its `propertyNames`), or as the value at the path (its own `pattern`, `minLength`,
/// `maxLength` and `not: { enum }`). The words of the first rule it breaks, with the rule's description
pub(crate) fn name_allowed(kind: SchemaKind, path: &[Step], key: bool, name: &str) -> Result<(), String> {
    let root = schemas::root(kind);
    let mut undecided = false;
    for (s, sure) in at(kind, path, &[], &mut undecided) {
        if !sure {
            continue;
        }
        let mut rule = if key { s.get("propertyNames") } else { Some(s) };
        for _ in 0..DEPTH {
            let Some(r) = rule else { break };
            name_holds(r, name).map_err(|why| match description(root, r) {
                Some(d) => format!("{why}: {d}"),
                None => why,
            })?;
            rule = r.get_str("$ref").and_then(|x| resolve(root, x));
        }
    }
    Ok(())
}

/// whether a name holds to one schema's rules for a string
fn name_holds(r: &'static Value, name: &str) -> Result<(), String> {
    if let Some(p) = r.get_str("pattern") {
        let re = schemas::regexp::compile(p)?;
        if !re.is_match(name) {
            return Err(format!("`{name}` is not of the form {p}"));
        }
    }
    let units = name.encode_utf16().count();
    if let Some(min) = r.get("minLength").and_then(Value::as_f64)
        && (units as f64) < min
    {
        return Err(format!("`{name}` is shorter than {min}"));
    }
    if let Some(max) = r.get("maxLength").and_then(Value::as_f64)
        && (units as f64) > max
    {
        return Err(format!("`{name}` is longer than {max}"));
    }
    if let Some(not) = r.get("not").and_then(|n| n.get_array("enum"))
        && not.iter().any(|v| v.as_str() == Some(name))
    {
        return Err(format!("`{name}` is a word the format keeps"));
    }
    Ok(())
}

/// a schema's `description`, or the one of the schema its `$ref` names
fn description(root: &'static Value, s: &'static Value) -> Option<String> {
    let mut s = s;
    for _ in 0..DEPTH {
        if let Some(d) = s.get_str("description") {
            return Some(d.to_string());
        }
        s = s.get_str("$ref").and_then(|r| resolve(root, r))?;
    }
    None
}

/// the JSON types a schema names, through its `$ref`
fn types(s: &'static Value) -> Vec<&'static str> {
    match s.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn shape(root: &'static Value, s: &'static Value) -> Shape {
    let mut s = s;
    for _ in 0..DEPTH {
        let t = types(s);
        if !t.is_empty() {
            return match t.as_slice() {
                ["object"] => Shape::Map,
                ["array"] => Shape::List,
                ts if ts.iter().all(|t| !matches!(*t, "object" | "array")) => Shape::Scalar,
                _ => Shape::Any,
            };
        }
        if s.get("properties").is_some() || s.get("additionalProperties").is_some() {
            return Shape::Map;
        }
        if s.get("enum").is_some() || s.get("const").is_some() {
            return Shape::Scalar;
        }
        match s.get_str("$ref").and_then(|r| resolve(root, r)) {
            Some(next) => s = next,
            None => return Shape::Any,
        }
    }
    Shape::Any
}

/// the schema a `$ref` names, inside its own file
fn resolve(root: &'static Value, r: &str) -> Option<&'static Value> {
    let path = r.strip_prefix("#/")?;
    path.split('/').try_fold(root, |x, k| {
        let k = k.replace("~1", "/").replace("~0", "~");
        match x {
            Value::Object(o) => o.get(&k),
            Value::Array(a) => k.parse::<usize>().ok().and_then(|i| a.get(i)),
            _ => None,
        }
    })
}

struct Walk {
    root: &'static Value,
    undecided: bool,
}

impl Walk {
    /// a schema and every schema that applies at the same value through it: its `$ref`, its `allOf`, the branches of
    /// its `anyOf` and `oneOf` (not for certain), and the branch of its `if` the value takes (both, not for certain,
    /// when that cannot be told)
    fn expand(&mut self, s: &'static Value, data: Option<&Value>, sure: bool, out: &mut Vec<Held>, depth: usize) {
        if depth > DEPTH || !s.is_object() {
            return;
        }
        if let Some(seen) = out.iter_mut().find(|(x, _)| std::ptr::eq(*x, s)) {
            seen.1 |= sure;
            return;
        }
        out.push((s, sure));
        if let Some(t) = s.get_str("$ref").and_then(|r| resolve(self.root, r)) {
            self.expand(t, data, sure, out, depth + 1);
        }
        for x in s.get_array("allOf").into_iter().flatten() {
            self.expand(x, data, sure, out, depth + 1);
        }
        for key in ["anyOf", "oneOf"] {
            for x in s.get_array(key).into_iter().flatten() {
                self.expand(x, data, false, out, depth + 1);
            }
        }
        if let Some(cond) = s.get("if") {
            self.undecided |= data.is_none();
            let holds = data.and_then(|d| holds(self.root, cond, d, 0));
            if holds != Some(false)
                && let Some(then) = s.get("then")
            {
                self.expand(then, data, sure && holds.is_some(), out, depth + 1);
            }
            if holds != Some(true)
                && let Some(other) = s.get("else")
            {
                self.expand(other, data, sure && holds.is_some(), out, depth + 1);
            }
        }
    }
}

/// the schemas of a step into a value where the schemas hold: a key's (its `properties` entry, else the
/// `patternProperties` that match it, else `additionalProperties`), an item's (`prefixItems`, else `items`)
fn children(kind: SchemaKind, held: &[Held], step: &Step) -> Vec<Held> {
    let mut out = Vec::new();
    for &(s, sure) in held {
        match step {
            Step::Key(k) => {
                if let Some(p) = s.get_object("properties").and_then(|p| p.get(k)) {
                    out.push((p, sure));
                    continue;
                }
                let mut matched = false;
                for (pattern, p) in s.get_object("patternProperties").into_iter().flat_map(|p| p.iter()) {
                    if schemas::validator(kind).regex(pattern).is_some_and(|re| re.is_match(k)) {
                        out.push((p, sure));
                        matched = true;
                    }
                }
                if !matched && let Some(a) = s.get("additionalProperties") {
                    out.push((a, sure));
                }
            }
            Step::Item(i) => match s.get_array("prefixItems").and_then(|p| p.get(*i)) {
                Some(p) => out.push((p, sure)),
                None => out.extend(s.get("items").map(|x| (x, sure))),
            },
        }
    }
    out
}

/// whether a value is valid for a schema, as far as this reader reads one: what an `if` asks in schemas/ (`required`,
/// `properties`, `const`, `enum`, `not`, `anyOf`, `allOf`, `oneOf`, `type`, `$ref`); None for what it does not read
fn holds(root: &'static Value, s: &'static Value, data: &Value, depth: usize) -> Option<bool> {
    if depth > DEPTH {
        return None;
    }
    let o = match s {
        Value::Bool(b) => return Some(*b),
        Value::Object(o) => o,
        _ => return None,
    };
    let mut all = Some(true);
    for (k, v) in o.iter() {
        let r = match k.as_str() {
            "$ref" => v.as_str().and_then(|r| resolve(root, r)).and_then(|t| holds(root, t, data, depth + 1)),
            "const" => same(data, v),
            "enum" => v.as_array().and_then(|xs| any(xs.iter().map(|x| same(data, x)))),
            "required" => match data {
                Value::Object(d) => {
                    v.as_array().map(|ks| ks.iter().all(|k| k.as_str().is_some_and(|k| d.contains_key(k))))
                }
                _ => Some(true),
            },
            "properties" => match (data, v) {
                (Value::Object(d), Value::Object(ps)) => {
                    every(ps.iter().filter_map(|(k, p)| Some(holds(root, p, d.get(k)?, depth + 1))))
                }
                (Value::Object(_), _) => None,
                _ => Some(true),
            },
            "not" => holds(root, v, data, depth + 1).map(|b| !b),
            "anyOf" => v.as_array().and_then(|xs| any(xs.iter().map(|x| holds(root, x, data, depth + 1)))),
            "allOf" => v.as_array().and_then(|xs| every(xs.iter().map(|x| holds(root, x, data, depth + 1)))),
            "oneOf" => v.as_array().and_then(|xs| {
                let rs: Option<Vec<bool>> = xs.iter().map(|x| holds(root, x, data, depth + 1)).collect();
                rs.map(|rs| rs.iter().filter(|b| **b).count() == 1)
            }),
            "type" => {
                let ts: Vec<&str> = match v {
                    Value::String(t) => vec![t.as_str()],
                    Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect(),
                    _ => return None,
                };
                Some(ts.iter().any(|t| is_type(data, t)))
            }
            "description" | "$comment" | "title" | "examples" | "default" | "deprecated" => Some(true),
            _ => None,
        };
        all = and(all, r);
        if all == Some(false) {
            return all;
        }
    }
    all
}

/// whether two values are equal, where they are scalars; None for a list or a map, which `if`s here never compare
fn same(a: &Value, b: &Value) -> Option<bool> {
    match (a, b) {
        (Value::Array(_) | Value::Object(_), _) | (_, Value::Array(_) | Value::Object(_)) => {
            (a.is_collection() == b.is_collection()).then_some(()).map_or(Some(false), |()| None)
        }
        _ => Some(a.strict_eq(b)),
    }
}

fn is_type(v: &Value, t: &str) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_bool(),
        "null" => v.is_null(),
        "number" => v.is_number(),
        "integer" => v.as_f64().is_some_and(|n| n.fract() == 0.0),
        _ => false,
    }
}

fn and(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

fn every(rs: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    let mut out = Some(true);
    for r in rs {
        out = and(out, r);
    }
    out
}

/// whether one holds: true if one does, false if none can, None if that cannot be told
fn any(rs: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    let mut out = Some(false);
    for r in rs {
        out = match (out, r) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        };
    }
    out
}
