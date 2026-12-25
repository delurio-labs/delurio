//! The two generated files, from what the reader found: each table an entity, each schema a JSON Schema by its name.

use std::collections::BTreeMap;

use delurio_core::js::{Object, Value, cmp_utf16};

use crate::config::{Config, Drizzle, Renames};
use crate::names;

pub struct Built {
    pub entities: Option<Object>,
    pub schemas: Option<Object>,
    /// what is left out or said in part, for the person who runs it
    pub notes: Vec<String>,
}

impl Built {
    /// what the files hold, in words
    pub fn counted(&self) -> String {
        let count = |doc: &Option<Object>, key: &str, one: &str, many: &str| {
            let n = doc.as_ref().and_then(|d| d.get(key)).and_then(Value::as_object).map(Object::len)?;
            Some(format!("{n} {}", if n == 1 { one } else { many }))
        };
        let parts = [
            count(&self.entities, "entities", "entity", "entities"),
            count(&self.schemas, "schemas", "schema", "schemas"),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}

fn s(text: impl Into<String>) -> Value {
    Value::String(text.into())
}

fn list(items: &[String]) -> Value {
    Value::Array(items.iter().map(s).collect())
}

fn texts(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

fn yes(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool) == Some(true)
}

fn each<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get_array(key).into_iter().flatten()
}

/// a map in the order of its names
fn by_name(mut entries: Vec<(String, Value)>) -> Value {
    entries.sort_by(|(a, _), (b, _)| cmp_utf16(a, b));
    let mut out = Object::new();
    for (k, v) in entries {
        out.insert(k, v);
    }
    Value::Object(out)
}

fn part(config: &Config, key: &str, value: Value) -> Object {
    let mut doc = Object::new();
    doc.insert("schema", s(delurio_core::schemas::FORMAT));
    doc.insert("kind", s("domain"));
    doc.insert("id", s(config.id.clone()));
    doc.insert(key, value);
    doc
}

pub fn build(config: &Config, declared: &Value) -> Result<Built, String> {
    let mut notes = Vec::new();
    let entities = match &config.drizzle {
        Some(d) => Some(part(config, "entities", entities(d, declared, &mut notes)?)),
        None => None,
    };
    let schemas = match &config.zod {
        Some(z) => {
            let mut all = Vec::new();
            let mut from: BTreeMap<String, String> = BTreeMap::new();
            let mut exports = Vec::new();
            for x in each(declared, "schemas") {
                let (export, file) = (x.get_str("export").unwrap_or(""), x.get_str("file").unwrap_or(""));
                exports.push(export.to_string());
                if z.except.iter().any(|e| e == export) {
                    continue;
                }
                let name = z.names.get(export).map_or_else(|| names::schema(export), str::to_string);
                once(&mut from, &name, &format!("{export} of {file}"), "schema", "zod.names")?;
                let schema = x.get("schema").map(|v| json_schema(v, &name)).unwrap_or(Value::Bool(true));
                all.push((name, sourced(schema, file)));
            }
            known(&z.names, &exports, "zod.names", "no schema of the modules")?;
            known_names(&z.except, &exports, "zod.except", "no schema of the modules")?;
            let marked = all.iter().map(|(_, v)| marks(v)).sum::<usize>();
            if marked > 0 {
                notes.push(format!(
                    "{marked} places of the Zod schemas hold what JSON Schema cannot say (a transform, a refinement): each is marked `$comment: \"unrepresentable: ...\"`"
                ));
            }
            Some(part(config, "schemas", by_name(all)))
        }
        None => None,
    };
    Ok(Built { entities, schemas, notes })
}

/// a name is one thing's: two that a rule names alike are told apart in the configuration
fn once(from: &mut BTreeMap<String, String>, name: &str, what: &str, kind: &str, key: &str) -> Result<(), String> {
    match from.insert(name.to_string(), what.to_string()) {
        Some(other) => Err(format!("{other} and {what} are both the {kind} {name}: name one of them in {key}")),
        None => Ok(()),
    }
}

/// a name the configuration gives to what is not there: a typo, or what the code no longer has
fn known(given: &Renames, there: &[String], key: &str, what: &str) -> Result<(), String> {
    known_names(&given.keys().map(str::to_string).collect::<Vec<_>>(), there, key, what)
}

fn known_names(given: &[String], there: &[String], key: &str, what: &str) -> Result<(), String> {
    match given.iter().find(|g| !there.contains(g)) {
        Some(g) => Err(format!("{key} names {g}, which is {what}")),
        None => Ok(()),
    }
}

// ---- tables ----

struct Table<'a> {
    raw: &'a Value,
    /// its name in the database, with its schema where it has one
    name: String,
    entity: String,
    /// its columns: the name in the database, and the field's
    columns: Vec<(String, String)>,
    /// its primary key, by the columns' names
    key: Vec<String>,
}

impl Table<'_> {
    fn field(&self, column: &str) -> String {
        self.columns.iter().find(|(c, _)| c == column).map_or(column, |(_, f)| f).to_string()
    }
    fn fields(&self, columns: &[String]) -> Vec<String> {
        columns.iter().map(|c| self.field(c)).collect()
    }
}

fn table_name(v: &Value) -> String {
    let name = v.get_str("name").unwrap_or("");
    v.get_str("schema").map_or_else(|| name.to_string(), |schema| format!("{schema}.{name}"))
}

fn entities(d: &Drizzle, declared: &Value, notes: &mut Vec<String>) -> Result<Value, String> {
    let there: Vec<String> = each(declared, "tables").map(table_name).collect();
    known(&d.names, &there, "drizzle.names", "no table of the modules")?;
    known_names(&d.except, &there, "drizzle.except", "no table of the modules")?;
    let mut tables = Vec::new();
    let mut from = BTreeMap::new();
    for raw in each(declared, "tables") {
        let name = table_name(raw);
        if d.except.contains(&name) {
            continue;
        }
        let own = raw.get_str("name").unwrap_or("");
        let entity = d.names.get(&name).map_or_else(|| names::entity(own, &d.strip, d.singular), str::to_string);
        let file = raw.get_str("file").unwrap_or("");
        once(&mut from, &entity, &format!("{name} of {file}"), "entity", "drizzle.names")?;
        let columns: Vec<(String, String)> = each(raw, "columns")
            .map(|c| (c.get_str("name").unwrap_or("").to_string(), c.get_str("key").unwrap_or("").to_string()))
            .collect();
        let mut key: Vec<String> = each(raw, "columns")
            .filter(|c| yes(c, "primary"))
            .filter_map(|c| c.get_str("name"))
            .map(str::to_string)
            .collect();
        if key.is_empty() {
            key = texts(each(raw, "primaryKeys").next());
        }
        tables.push(Table { raw, name, entity, columns, key });
    }
    let mut refs_used = Vec::new();
    let mut unknown_types = BTreeMap::new();
    let mut out = Vec::new();
    for t in &tables {
        out.push((t.entity.clone(), entity(d, t, &tables, &mut refs_used, &mut unknown_types, notes)?));
    }
    known(&d.refs, &refs_used, "drizzle.refs", "no foreign key of the tables")?;
    for (kind, field) in unknown_types {
        notes.push(format!(
            "the column type {kind} ({field}) is none delurio knows: its fields take any value, until drizzle.types gives its JSON Schema"
        ));
    }
    Ok(by_name(out))
}

fn entity(
    d: &Drizzle,
    t: &Table<'_>,
    tables: &[Table<'_>],
    refs_used: &mut Vec<String>,
    unknown_types: &mut BTreeMap<String, String>,
    notes: &mut Vec<String>,
) -> Result<Value, String> {
    // what is unique by one field alone is the field's own `unique`; the rest are the entity's `indexes`
    let mut unique: BTreeMap<String, Value> = BTreeMap::new();
    // the sets of columns no two rows share
    let mut alone: Vec<Vec<String>> = vec![t.key.clone()];
    let mut indexes = Object::new();
    for c in each(t.raw, "columns").filter(|c| yes(c, "unique")) {
        let name = c.get_str("name").unwrap_or("").to_string();
        alone.push(vec![name.clone()]);
        unique.insert(name, Value::Bool(true));
    }
    for u in each(t.raw, "uniques") {
        let columns = texts(u.get("columns"));
        alone.push(columns.clone());
        let nulls = yes(u, "nullsNotDistinct");
        if let ([one], false) = (columns.as_slice(), nulls) {
            unique.insert(one.clone(), Value::Bool(true));
            continue;
        }
        let mut index = Object::new();
        index.insert("fields", list(&t.fields(&columns)));
        index.insert("unique", Value::Bool(true));
        if nulls {
            index.insert("nullsNotDistinct", Value::Bool(true));
        }
        indexes.insert(u.get_str("name").unwrap_or("unique"), Value::Object(index));
    }
    for i in each(t.raw, "indexes") {
        let (is_unique, condition) = (yes(i, "unique"), i.get_str("where"));
        // an index that is neither says how the data is found, and nothing about the data
        if !is_unique && condition.is_none() {
            continue;
        }
        let on: Vec<&Value> = each(i, "on").collect();
        let columns: Vec<String> = on.iter().filter_map(|x| x.get_str("column")).map(str::to_string).collect();
        if is_unique && condition.is_none() {
            if columns.len() == on.len() {
                alone.push(columns.clone());
            }
            if let [one] = on.as_slice() {
                if let Some(column) = one.get_str("column") {
                    unique.insert(column.to_string(), Value::Bool(true));
                    continue;
                }
                let lower = one.get_str("sql").and_then(|sql| sql.strip_prefix("lower(")?.strip_suffix(')'));
                if let Some((column, _)) = t.columns.iter().find(|(c, _)| lower == Some(c.as_str())) {
                    unique.entry(column.clone()).or_insert_with(|| s("case-insensitive"));
                    continue;
                }
            }
        }
        let mut index = Object::new();
        let place = |x: &&Value| match x.get_str("column") {
            Some(column) => s(t.field(column)),
            None => (*x).clone(),
        };
        index.insert("fields", Value::Array(on.iter().map(place).collect()));
        if is_unique {
            index.insert("unique", Value::Bool(true));
        }
        if let Some(sql) = condition {
            index.insert("where", s(sql));
        }
        let own = t.raw.get_str("name").unwrap_or("");
        // as drizzle-kit names one that has no name
        let name = i.get_str("name").map_or_else(|| format!("{own}_{}_index", columns.join("_")), str::to_string);
        indexes.insert(name, Value::Object(index));
    }

    let mut refs = Vec::new();
    let mut references: BTreeMap<String, String> = BTreeMap::new();
    let mut named = BTreeMap::new();
    for key in each(t.raw, "foreignKeys") {
        let columns = texts(key.get("columns"));
        let id = format!("{}.{}", t.name, columns.join("+"));
        refs_used.push(id.clone());
        let to = key.get("to").map(table_name).unwrap_or_default();
        let Some(target) = tables.iter().find(|x| x.name == to) else {
            notes.push(format!("{id} refers to {to}, which is no entity here: the ref is left out"));
            continue;
        };
        let to_columns = texts(key.get("toColumns"));
        let name = d.refs.get(&id).map(str::to_string).unwrap_or_else(|| match columns.as_slice() {
            [one] => names::reference(one, &d.strip),
            _ => names::camel(&target.entity),
        });
        once(&mut named, &name, &id, &format!("ref of {},", t.entity), "drizzle.refs")?;
        let mut r = Object::new();
        r.insert("fields", list(&t.fields(&columns)));
        r.insert("target", s(target.entity.clone()));
        if to_columns != target.key {
            r.insert("targetFields", list(&target.fields(&to_columns)));
        } else if let [one] = columns.as_slice() {
            references.entry(one.clone()).or_insert_with(|| target.entity.clone());
        }
        let same = |set: &Vec<String>| !set.is_empty() && set.iter().all(|c| columns.contains(c));
        let single = alone.iter().any(same);
        r.insert("cardinality", s(if single { "one-to-one" } else { "many-to-one" }));
        for on in ["onDelete", "onUpdate"] {
            if let Some(does) = key.get_str(on).filter(|x| *x != "no action") {
                r.insert(on, s(does));
            }
        }
        refs.push((name, Value::Object(r)));
    }

    let mut fields = Object::new();
    let mut required = Vec::new();
    for c in each(t.raw, "columns") {
        let (column, field) = (c.get_str("name").unwrap_or(""), c.get_str("key").unwrap_or(""));
        // a primary key is never empty, whether the table says so or not
        let filled = yes(c, "notNull") || t.key.iter().any(|k| k == column);
        if filled {
            required.push(field.to_string());
        }
        let mut f = match column_schema(d, c) {
            Some(f) => f,
            None => {
                let kind = c.get_str("type").unwrap_or("").to_string();
                unknown_types.entry(bare(&kind).0).or_insert_with(|| format!("{}.{column}", t.name));
                let mut any = Object::new();
                any.insert("$comment", s(format!("unrepresentable: {kind}")));
                any
            }
        };
        if !filled {
            or_null(&mut f);
        }
        if let Some(default) = c.get("default") {
            f.insert("default", default.clone());
        }
        if let Some(target) = references.get(column) {
            f.insert("references", s(target.clone()));
        }
        if let Some(how) = unique.get(column) {
            f.insert("unique", how.clone());
        }
        let mut held = Object::new();
        held.insert("name", s(column));
        held.insert("type", c.get("type").cloned().unwrap_or(Value::Null));
        if let Some(sql) = c.get_str("defaultSql") {
            held.insert("default", s(sql));
        }
        if let Some(sql) = c.get_str("generated") {
            held.insert("generated", s(sql));
        } else if yes(c, "identity") {
            held.insert("generated", s("identity"));
        }
        if yes(c, "defaultByApp") {
            held.insert("setBy", s("app"));
        }
        f.insert("column", Value::Object(held));
        fields.insert(field, Value::Object(f));
    }

    let mut e = Object::new();
    e.insert("table", s(t.name.clone()));
    let key = t.fields(&t.key);
    if !key.is_empty() && key != ["id"] {
        e.insert("key", list(&key));
    }
    if !required.is_empty() {
        e.insert("required", list(&required));
    }
    e.insert("fields", Value::Object(fields));
    if !refs.is_empty() {
        e.insert("refs", by_name(refs));
    }
    if !indexes.is_empty() {
        e.insert("indexes", by_name(indexes.iter().map(|(k, v)| (k.clone(), v.clone())).collect()));
    }
    let checks: Vec<(String, Value)> =
        each(t.raw, "checks").filter_map(|c| Some((c.get_str("name")?.to_string(), s(c.get_str("sql")?)))).collect();
    if !checks.is_empty() {
        e.insert("checks", by_name(checks));
    }
    e.insert("source", s(t.raw.get_str("file").unwrap_or("")));
    Ok(Value::Object(e))
}

/// a SQL type without its parameters, and them: `varchar(255)` -> `varchar` and `[255]`; `timestamp (3) with time zone`
/// -> `timestamp with time zone` and `[3]`
fn bare(kind: &str) -> (String, Vec<f64>) {
    let Some((before, rest)) = kind.split_once('(') else { return (kind.to_string(), Vec::new()) };
    let Some((inside, after)) = rest.split_once(')') else { return (kind.to_string(), Vec::new()) };
    let name = format!("{} {}", before.trim_end(), after.trim_start());
    let name = if after.starts_with("[]") { name.replacen(" [", "[", 1) } else { name };
    (name.trim_end().to_string(), inside.split(',').filter_map(|n| n.trim().parse().ok()).collect())
}

fn schema_of(kind: &str) -> Object {
    let mut o = Object::new();
    o.insert("type", s(kind));
    o
}

fn formatted(format: &str) -> Object {
    let mut o = schema_of("string");
    o.insert("format", s(format));
    o
}

/// The JSON Schema of a column's value as the application holds it, written as JSON: what a record of the entity
/// (`examples`) shows. None for a type nobody has said the schema of.
fn column_schema(d: &Drizzle, c: &Value) -> Option<Object> {
    value_schema(d, c, c.get_str("type").unwrap_or(""))
}

fn value_schema(d: &Drizzle, c: &Value, kind: &str) -> Option<Object> {
    let (name, params) = bare(kind);
    if let Some(Value::Object(own)) = d.types.get(&name) {
        return Some(own.clone());
    }
    if let Some(items) = kind.strip_suffix("[]") {
        let mut o = schema_of("array");
        o.insert("items", Value::Object(value_schema(d, c, items)?));
        return Some(o);
    }
    let values = each(c, "values").cloned().collect::<Vec<_>>();
    if !values.is_empty() {
        let mut o = schema_of("string");
        o.insert("enum", Value::Array(values));
        return Some(o);
    }
    // how Drizzle reads it, by the first word: 0.x says `number`, 1.x `number int53`
    let reads = c.get_str("reads").unwrap_or("").split(' ').next().unwrap_or("");
    let as_text = reads == "string";
    Some(match name.as_str() {
        "uuid" => formatted("uuid"),
        "text" | "varchar" | "char" | "bpchar" | "citext" => {
            let mut o = schema_of("string");
            if let Some(n) = params.first() {
                o.insert("maxLength", Value::Number(*n));
            }
            o
        }
        "smallint" | "integer" | "bigint" | "smallserial" | "serial" | "bigserial" => {
            schema_of(if as_text { "string" } else { "integer" })
        }
        "real" | "double precision" => schema_of("number"),
        // an exact number is kept as its digits, unless the project asks Drizzle for a number
        "numeric" => schema_of(match reads {
            "number" => "number",
            "bigint" => "integer",
            _ => "string",
        }),
        "boolean" => schema_of("boolean"),
        // Postgres' own text of a moment is not RFC 3339's
        n if n.starts_with("timestamp") => {
            if as_text {
                schema_of("string")
            } else {
                formatted("date-time")
            }
        }
        "date" => formatted(if as_text { "date" } else { "date-time" }),
        "inet" | "cidr" | "macaddr" | "macaddr8" => schema_of("string"),
        n if n.starts_with("time") || n.starts_with("interval") => schema_of("string"),
        "bytea" => {
            let mut o = schema_of("string");
            o.insert("contentEncoding", s("base64"));
            o
        }
        // any JSON: what it holds is the application's own, which the hand-written part says
        "json" | "jsonb" => Object::new(),
        _ => return None,
    })
}

/// a schema that takes `null` too; one that takes any value does already
fn or_null(schema: &mut Object) {
    let null = s("null");
    match schema.get_mut("type") {
        Some(Value::Array(types)) if !types.contains(&null) => types.push(null),
        Some(Value::Array(_)) | None => {}
        Some(one) => *one = Value::Array(vec![one.clone(), null]),
    }
    if let Some(Value::Array(values)) = schema.get_mut("enum") {
        values.push(Value::Null);
    }
}

// ---- schemas ----

/// the keywords of JSON Schema 2020-12 whose value is a schema, a list of schemas or a map of them, and the others the
/// domain's schema takes; what else a schema carries (Zod's `id`, a project's own `meta`) is no JSON Schema
const ONE: [&str; 11] = [
    "not",
    "if",
    "then",
    "else",
    "items",
    "contains",
    "additionalProperties",
    "propertyNames",
    "unevaluatedItems",
    "unevaluatedProperties",
    "contentSchema",
];
const LIST: [&str; 4] = ["allOf", "anyOf", "oneOf", "prefixItems"];
const MAP: [&str; 4] = ["$defs", "dependentSchemas", "properties", "patternProperties"];
const PLAIN: [&str; 33] = [
    "$comment",
    "title",
    "description",
    "type",
    "const",
    "enum",
    "format",
    "pattern",
    "minLength",
    "maxLength",
    "minimum",
    "exclusiveMinimum",
    "maximum",
    "exclusiveMaximum",
    "multipleOf",
    "minItems",
    "maxItems",
    "uniqueItems",
    "minContains",
    "maxContains",
    "minProperties",
    "maxProperties",
    "required",
    "dependentRequired",
    "default",
    "deprecated",
    "readOnly",
    "writeOnly",
    "examples",
    "contentEncoding",
    "contentMediaType",
    "$anchor",
    "$dynamicAnchor",
];

/// a schema as the domain keeps it under `schemas.<name>`: a `$ref` within it is from the domain's own root
fn json_schema(v: &Value, name: &str) -> Value {
    let Value::Object(o) = v else { return v.clone() };
    let mut out = Object::new();
    for (k, x) in o.iter() {
        let kept = match (k.as_str(), x) {
            ("$ref", Value::String(r)) => {
                let name = name.replace('~', "~0").replace('/', "~1");
                s(r.strip_prefix('#').map_or_else(|| r.clone(), |at| format!("#/schemas/{name}{at}")))
            }
            (one, _) if ONE.contains(&one) => json_schema(x, name),
            (many, Value::Array(a)) if LIST.contains(&many) => {
                Value::Array(a.iter().map(|x| json_schema(x, name)).collect())
            }
            (many, Value::Object(m)) if MAP.contains(&many) => {
                let mut each = Object::new();
                for (k, x) in m.iter() {
                    each.insert(k.clone(), json_schema(x, name));
                }
                Value::Object(each)
            }
            (plain, _) if PLAIN.contains(&plain) => x.clone(),
            _ => continue,
        };
        out.insert(k.clone(), kept);
    }
    Value::Object(out)
}

fn sourced(schema: Value, file: &str) -> Value {
    let Value::Object(mut o) = schema else { return schema };
    o.insert("source", s(file));
    Value::Object(o)
}

/// how many places of a schema are marked as saying less than the code holds
fn marks(v: &Value) -> usize {
    match v {
        Value::Object(o) => {
            let own = o.get("$comment").and_then(Value::as_str).is_some_and(|c| c.starts_with("unrepresentable: "));
            usize::from(own) + o.values().map(marks).sum::<usize>()
        }
        Value::Array(a) => a.iter().map(marks).sum(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delurio_core::js::{json_parse, stringify};

    #[test]
    fn a_type_without_its_parameters() {
        assert_eq!(bare("varchar(255)"), ("varchar".to_string(), vec![255.0]));
        assert_eq!(bare("numeric(10, 2)"), ("numeric".to_string(), vec![10.0, 2.0]));
        assert_eq!(bare("timestamp (3) with time zone").0, "timestamp with time zone");
        assert_eq!(bare("varchar(8)[]").0, "varchar[]");
        assert_eq!(bare("uuid").0, "uuid");
    }

    #[test]
    fn a_schema_keeps_what_json_schema_says_and_points_from_the_domain_s_root() {
        let v = json_parse(
            r##"{"$schema":"x","id":"Tree","hint":1,"type":"object","properties":{"id":{"type":"string"},"kids":{"type":"array","items":{"$ref":"#"}},"b":{"$ref":"#/$defs/B"}},"$defs":{"B":{"id":"B","type":"null"}},"default":{"id":1}}"##,
        )
        .unwrap();
        assert_eq!(
            stringify(&json_schema(&v, "Tree")),
            r##"{"type":"object","properties":{"id":{"type":"string"},"kids":{"type":"array","items":{"$ref":"#/schemas/Tree"}},"b":{"$ref":"#/schemas/Tree/$defs/B"}},"$defs":{"B":{"type":"null"}},"default":{"id":1}}"##
        );
    }

    fn config(drizzle: &str) -> Config {
        let dir = std::env::temp_dir().join(format!(
            "delurio-extract-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("domain.extract.yaml");
        let text = format!(
            "schema: delurio-graph/0\nkind: domain-extract\nid: shop\ndrizzle: {{ modules: [a.ts]{drizzle} }}\n"
        );
        std::fs::write(&file, text).unwrap();
        let read = Config::read(&file.to_string_lossy()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        read
    }

    fn table(name: &str, columns: &str, rest: &str) -> String {
        format!(r#"{{"name":"{name}","file":"db/{name}.ts","columns":[{columns}]{rest}}}"#)
    }
    fn column(name: &str, kind: &str, rest: &str) -> String {
        format!(r#"{{"name":"{name}","key":"{}","type":"{kind}","reads":"string"{rest}}}"#, names::camel(name))
    }
    fn built(drizzle: &str, tables: &[String]) -> Result<Built, String> {
        let declared = json_parse(&format!(r#"{{"tables":[{}]}}"#, tables.join(","))).unwrap();
        build(&config(drizzle), &declared)
    }
    fn at(b: &Built, path: &[&str]) -> String {
        let mut v = b.entities.as_ref().unwrap().get("entities").unwrap();
        for k in path {
            v = v.get(k).unwrap_or_else(|| panic!("{path:?}"));
        }
        stringify(v)
    }

    const ID: &str = r#","primary":true,"notNull":true"#;

    #[test]
    fn what_is_unique_and_what_points_where() {
        let users = table(
            "users",
            &[column("id", "uuid", ID), column("email", "text", r#","notNull":true"#), column("tenant", "uuid", "")]
                .join(","),
            r#","indexes":[{"name":"users_email","unique":true,"on":[{"sql":"lower(email)"}],"where":null},{"name":"users_tenant","unique":false,"on":[{"column":"tenant"}],"where":null}]"#,
        );
        let profiles = table(
            "profiles",
            &[column("user_id", "uuid", ID), column("backup_user_id", "uuid", "")].join(","),
            r#","foreignKeys":[{"columns":["user_id"],"to":{"name":"users"},"toColumns":["id"],"onDelete":"cascade","onUpdate":"no action"},{"columns":["backup_user_id"],"to":{"name":"users"},"toColumns":["email"],"onDelete":"set null"},{"columns":["backup_user_id"],"to":{"name":"gone"},"toColumns":["id"]}]"#,
        );
        let b = built("", &[users, profiles]).unwrap();
        assert_eq!(at(&b, &["User", "fields", "email", "unique"]), r#""case-insensitive""#);
        // an index that only makes a query fast is not the domain's
        assert!(b.entities.as_ref().unwrap().get("entities").unwrap().get("User").unwrap().get("indexes").is_none());
        assert_eq!(at(&b, &["User", "fields", "tenant", "type"]), r#"["string","null"]"#);
        assert_eq!(at(&b, &["Profile", "key"]), r#"["userId"]"#);
        assert_eq!(at(&b, &["Profile", "fields", "userId", "references"]), r#""User""#);
        assert_eq!(
            at(&b, &["Profile", "refs"]),
            r#"{"backupUser":{"fields":["backupUserId"],"target":"User","targetFields":["email"],"cardinality":"many-to-one","onDelete":"set null"},"user":{"fields":["userId"],"target":"User","cardinality":"one-to-one","onDelete":"cascade"}}"#
        );
        assert_eq!(b.notes, ["profiles.backup_user_id refers to gone, which is no entity here: the ref is left out"]);
    }

    #[test]
    fn a_type_nobody_knows_is_marked_until_the_configuration_says_it() {
        let t = || table("events", &column("at_tx", "xid8", ""), "");
        let b = built("", &[t()]).unwrap();
        assert_eq!(at(&b, &["Event", "fields", "atTx", "$comment"]), r#""unrepresentable: xid8""#);
        assert!(b.notes[0].starts_with("the column type xid8 (events.at_tx) is none delurio knows"), "{:?}", b.notes);
        let b = built(", types: { xid8: { type: string } }", &[t()]).unwrap();
        assert_eq!(at(&b, &["Event", "fields", "atTx", "type"]), r#"["string","null"]"#);
        assert!(b.notes.is_empty());
    }

    #[test]
    fn a_name_that_is_two_things_or_none_stops_the_run() {
        let tables =
            [table("oauth_users", &column("id", "uuid", ID), ""), table("users", &column("id", "uuid", ID), "")];
        let said = |drizzle: &str| built(drizzle, &tables).err().unwrap_or_default();
        assert_eq!(
            said(", strip: [oauth_]"),
            "oauth_users of db/oauth_users.ts and users of db/users.ts are both the entity User: name one of them in drizzle.names"
        );
        assert_eq!(said(", strip: [oauth_], names: { oauth_users: Account }"), "");
        assert_eq!(said(", strip: [oauth_], except: [users]"), "");
        assert_eq!(said(", names: { user: Person }"), "drizzle.names names user, which is no table of the modules");
        assert_eq!(said(", refs: { users.x: y }"), "drizzle.refs names users.x, which is no foreign key of the tables");
    }
}
