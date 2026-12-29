//! A binding as this machine reads it (SPEC.md §7): what `delurio replay` sends of it, and the values and commands it
//! gives only here. The engine names a binding of the checkout, a place in it and a walk; everything else is read from
//! the checkout's own file (D:cli-commands-stay-home, D:cli-secrets-only-when-asked).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use delurio_core::js::{Object, Value, json_parse, to_js_string};
use delurio_core::yaml::read_yaml;
use regex::Regex;
use serde::Deserialize;

/// a `{placeholder}`, as the engine finds one
static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{([A-Za-z_][A-Za-z0-9_.-]*)\}").expect("the pattern compiles"));

/// the keys a binding that `extends` another merges with it, name by name
const MERGED: [&str; 14] = [
    "apps",
    "data",
    "vars",
    "accounts",
    "scenarios",
    "events",
    "states",
    "nodes",
    "samples",
    "browser",
    "effects",
    "settle",
    "commands",
    "gallery",
];

/// the keys that hold no action: a map with `run` under one is words
const NO_ACTIONS: [&str; 6] = ["apps", "data", "vars", "accounts", "browser", "commands"];

/// the data source a binding need not declare: this process's own environment, `{env.NAME}`
const ENV: &str = "env";

/// Why a binding, a value or a command of it cannot be had.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct BindingError(pub String);

fn err<T>(said: impl Into<String>) -> Result<T, BindingError> {
    Err(BindingError(said.into()))
}

/// Which walk asks: its scenario, the account that acts where it is not the scenario's own, and its id.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Walk {
    /// the scenario, by its name in the binding; none before one has begun
    #[serde(default)]
    pub scenario: Option<String>,
    /// the account that acts (an action's `as`)
    #[serde(default, rename = "as")]
    pub acting: Option<String>,
    /// `{walk}`
    pub walk: String,
}

impl Walk {
    /// Whether `{walk}` is one a replay makes: a few lowercase letters and digits. It reaches a command's arguments and
    /// a file's path, so nothing else is taken.
    fn is_sound(&self) -> bool {
        (1..=16).contains(&self.walk.len()) && self.walk.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    }
}

/// A binding, read with what it extends.
#[derive(Debug, Clone)]
pub struct Binding {
    /// its file, absolute
    pub file: PathBuf,
    /// every file it was read from, itself first, absolute
    pub files: Vec<PathBuf>,
    /// the flow it binds
    pub flow: String,
    /// where its commands run and its data is, absolute
    pub root: PathBuf,
    raw: Object,
    /// every placeholder it writes anywhere
    used: BTreeSet<String>,
}

/// a command of the binding, filled in and ready to run
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filled {
    /// the program and its arguments
    pub argv: Vec<String>,
    /// what its output must hold (`expect`)
    pub expect: Option<String>,
    /// the names its output is kept under (`keep: { name: stdout }`)
    pub keep: Vec<String>,
    /// the values taken from a dotenv source or the environment on the way: masked in whatever is said of it
    pub secrets: BTreeSet<String>,
}

/// a value a step asked for
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given {
    /// the value
    pub value: String,
    /// whether it is a secret (a dotenv source's, or the environment's)
    pub secret: bool,
}

/// What a walk's commands kept of their output, by name.
pub type Kept = BTreeMap<String, String>;

fn expand(path: &str, from: &Path) -> PathBuf {
    let home = (path == "~" || path.starts_with("~/")).then(std::env::home_dir).flatten();
    let path = home.map_or_else(|| PathBuf::from(path), |home| home.join(path[1..].trim_start_matches('/')));
    normal(&from.join(path))
}

/// a path with its `.` and `..` taken away, by its text alone
pub fn normal(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn read_raw(file: &Path, seen: &mut Vec<PathBuf>) -> Result<Object, BindingError> {
    let shown = file.display();
    if seen.iter().any(|s| s == file) {
        return err(format!("{shown} extends itself"));
    }
    seen.push(file.to_path_buf());
    let text = std::fs::read_to_string(file).map_err(|e| BindingError(format!("{shown} cannot be read: {e}")))?;
    let value = read_yaml(&text).map_err(|e| BindingError(format!("{shown}: not YAML: {}", e.first_line())))?;
    let Value::Object(mut raw) = value else { return err(format!("{shown} is not a binding")) };
    if raw.get("kind").and_then(Value::as_str) != Some("binding") {
        return err(format!("{shown} is not a binding (kind: binding is missing)"));
    }
    let folder = file.parent().unwrap_or(Path::new("/"));
    if let Some(root) = raw.get("root").and_then(Value::as_str) {
        let root = expand(root, folder).to_string_lossy().into_owned();
        raw.insert("root", Value::String(root));
    }
    let Some(extends) = raw.get("extends").and_then(Value::as_str).map(str::to_string) else { return Ok(raw) };
    let base = read_raw(&normal(&folder.join(extends)), seen)?;
    let mut out = base.clone();
    for (k, v) in raw.iter() {
        let merged = match (MERGED.contains(&k.as_str()), base.get(k), v) {
            (true, Some(Value::Object(under)), Value::Object(over)) => {
                let mut both = under.clone();
                for (name, x) in over.iter() {
                    both.insert(name.clone(), x.clone());
                }
                Value::Object(both)
            }
            (true, Some(under), Value::Null) => under.clone(),
            _ => v.clone(),
        };
        out.insert(k.clone(), merged);
    }
    Ok(out)
}

fn strings<'a>(v: &'a Value, found: &mut impl FnMut(&'a str)) {
    match v {
        Value::String(s) => found(s),
        Value::Array(list) => list.iter().for_each(|x| strings(x, found)),
        Value::Object(o) => o.values().for_each(|x| strings(x, found)),
        _ => {}
    }
}

fn dotenv(text: &str) -> Object {
    let mut out = Object::new();
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else { continue };
        let name = name.trim();
        let named = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !named {
            continue;
        }
        let v = value.trim();
        let quoted =
            v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')));
        out.insert(name, Value::String(if quoted { &v[1..v.len() - 1] } else { v }.to_string()));
    }
    out
}

/// a text or a number as a placeholder is filled with it; None for anything else
fn scalar(v: &Value) -> Option<String> {
    matches!(v, Value::String(_) | Value::Number(_)).then(|| to_js_string(v))
}

impl Binding {
    /// The binding at `file`, with every binding it extends.
    ///
    /// # Errors
    /// When a file cannot be read, is no binding, or names no flow.
    pub fn read(file: &Path) -> Result<Self, BindingError> {
        let mut files = Vec::new();
        let raw = read_raw(file, &mut files)?;
        let Some(flow) = raw.get("flow").and_then(Value::as_str).map(str::to_string) else {
            return err(format!("{} names no flow", file.display()));
        };
        let root = raw
            .get("root")
            .and_then(Value::as_str)
            .map_or_else(|| file.parent().unwrap_or(Path::new("/")).to_path_buf(), PathBuf::from);
        let mut used = BTreeSet::new();
        for v in raw.values() {
            strings(v, &mut |s| {
                used.extend(PLACEHOLDER.captures_iter(s).map(|c| c[1].to_string()));
            });
        }
        Ok(Self { file: file.to_path_buf(), files, flow, root, raw, used })
    }

    /// The addresses of its apps, as written.
    pub fn apps(&self) -> Vec<(String, String)> {
        let apps = self.raw.get("apps").and_then(Value::as_object);
        apps.map(|a| a.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
            .unwrap_or_default()
    }

    /// Where the baselines of its gallery are, as written (SPEC.md §7, `gallery.baseline`): relative to its own file, and
    /// `gallery/<flow id>` beside it where it says nothing.
    pub fn baselines(&self) -> PathBuf {
        let folder = self.file.parent().unwrap_or(Path::new("/"));
        let written = self.raw.get("gallery").and_then(|g| g.get_str("baseline")).filter(|b| !b.is_empty());
        normal(&written.map_or_else(|| folder.join("gallery").join(&self.flow), |b| folder.join(b)))
    }

    /// How long each of its commands may run (SPEC.md §7, `commands.timeout`).
    pub fn command_time(&self) -> std::time::Duration {
        let seconds = self.raw.get("commands").and_then(|c| c.get("timeout")).and_then(Value::as_f64);
        std::time::Duration::from_secs_f64(seconds.filter(|s| (0.001..=1800.0).contains(s)).unwrap_or(180.0))
    }

    /// Whether `name` is of this machine alone: a value of a data source, or `env.<NAME>`.
    fn source(&self, name: &str) -> Option<(&str, Option<&Value>)> {
        let head = name.split_once('.')?.0;
        let declared = self.raw.get("data").and_then(|d| d.get(head));
        match declared {
            Some(source) => {
                let key = self.raw.get("data").and_then(Value::as_object)?.iter().find(|(k, _)| *k == head)?.0;
                Some((key, Some(source)))
            }
            None => (head == ENV).then_some((ENV, None)),
        }
    }

    /// A value of a data source, as it is now: the file is read again each time, since a command may have just written it.
    fn data(&self, name: &str, walk: &str) -> Result<Given, BindingError> {
        let Some((head, source)) = self.source(name) else {
            return err(format!("{{{name}}} is no value of the binding"));
        };
        let path: Vec<&str> = name.split('.').skip(1).collect();
        let Some(source) = source else {
            let variable = path.join(".");
            return match std::env::var(&variable) {
                Ok(value) => Ok(Given { value, secret: true }),
                Err(_) => err(format!("{{{name}}}: {variable} is not set in this environment")),
            };
        };
        let (kind, file) = match (source.get_str("json"), source.get_str("dotenv")) {
            (Some(f), None) => ("json", f),
            (None, Some(f)) => ("dotenv", f),
            _ => return err(format!("data {head}: {{ json: <path> }} or {{ dotenv: <path> }}")),
        };
        let file = expand(&file.replace("{walk}", walk), &self.root);
        let text = std::fs::read_to_string(&file).map_err(|e| {
            let why = if e.kind() == std::io::ErrorKind::NotFound { "does not exist".into() } else { e.to_string() };
            BindingError(format!("{{{name}}}: data {head}, {}, {why}", file.display()))
        })?;
        let value = if kind == "json" {
            // the parser's own words may quote the file: only that it is not JSON is said
            json_parse(&text).map_err(|_| BindingError(format!("data {head}: {} is not JSON", file.display())))?
        } else {
            Value::Object(dotenv(&text))
        };
        let mut at = Some(&value);
        for key in &path {
            at = at.and_then(|v| match v {
                Value::Array(list) => key.parse::<usize>().ok().and_then(|i| list.get(i)),
                _ => v.get(key),
            });
        }
        match at.and_then(scalar) {
            Some(value) => Ok(Given { value, secret: kind == "dotenv" }),
            None => err(format!("{{{name}}} is not a value in data {head}")),
        }
    }

    /// The value a step asked for by its name (D:cli-secrets-only-when-asked).
    ///
    /// # Errors
    /// When the binding writes that name nowhere, it is no value of a data source or the environment, or it cannot be
    /// read now.
    pub fn value(&self, name: &str, walk: &Walk) -> Result<Given, BindingError> {
        if !self.used.contains(name) {
            return err(format!("{{{name}}} is used nowhere in {}", self.shown()));
        }
        if !walk.is_sound() {
            return err("the walk's id is not one");
        }
        self.data(name, &walk.walk)
    }

    fn shown(&self) -> String {
        self.file.file_name().map_or_else(String::new, |f| f.to_string_lossy().into_owned())
    }

    /// what the binding itself gives a name: the acting account's `account.<field>`, a var, an account's field
    fn own(
        &self,
        name: &str,
        scenario: Option<&Value>,
        account: Option<&Value>,
    ) -> Result<Option<String>, BindingError> {
        if let Some(v) = name.strip_prefix("account.").and_then(|f| account?.get(f)) {
            return Ok(Some(to_js_string(v)));
        }
        let mut path = name.split('.');
        let head = path.next().unwrap_or_default();
        let var = scenario
            .and_then(|s| s.get("vars"))
            .and_then(|v| v.get(head))
            .or_else(|| self.raw.get("vars").and_then(|v| v.get(head)));
        if let Some(var) = var {
            let mut at = Some(var);
            for key in path {
                at = at.and_then(|v| match v {
                    Value::Array(list) => key.parse::<usize>().ok().and_then(|i| list.get(i)),
                    _ => v.get(key),
                });
            }
            return match at {
                Some(v) if !v.is_collection() => Ok(Some(to_js_string(v))),
                Some(_) => err(format!("{{{name}}} is a map or a list; name one of its values")),
                None => err(format!("{{{name}}}: the var {head} has no such value")),
            };
        }
        Ok(account.and_then(|a| a.get(name)).map(to_js_string))
    }

    fn fill(
        &self,
        text: &str,
        walk: &Walk,
        kept: &Kept,
        secrets: &mut BTreeSet<String>,
        depth: usize,
    ) -> Result<String, BindingError> {
        if depth > 8 {
            return err("placeholders nest too deep");
        }
        let scenario = match &walk.scenario {
            None => None,
            Some(id) => match self.raw.get("scenarios").and_then(|s| s.get(id)) {
                Some(s) => Some(s),
                None => return err(format!("{} has no scenario {id}", self.shown())),
            },
        };
        let acting = walk.acting.as_deref().or_else(|| scenario?.get_str("as"));
        let account = match acting {
            None => None,
            Some(name) => match self.raw.get("accounts").and_then(|a| a.get(name)) {
                Some(a) => Some(a),
                None => return err(format!("{} has no account {name}", self.shown())),
            },
        };
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for found in PLACEHOLDER.captures_iter(text) {
            let whole = found.get(0).expect("a match has its whole");
            let name = &found[1];
            out.push_str(&text[last..whole.start()]);
            last = whole.end();
            if name == "walk" {
                out.push_str(&walk.walk);
            } else if let Some(v) = kept.get(name) {
                out.push_str(v);
            } else if let Some(own) = self.own(name, scenario, account)? {
                out.push_str(&self.fill(&own, walk, kept, secrets, depth + 1)?);
            } else if let Some(app) = self.raw.get("apps").and_then(|a| a.get_str(name)) {
                out.push_str(app.trim_end_matches('/'));
            } else if self.source(name).is_some() {
                let given = self.data(name, &walk.walk)?;
                if given.secret && !given.value.is_empty() {
                    secrets.insert(given.value.clone());
                }
                out.push_str(&given.value);
            } else if let Some(locale) = self.locale(name) {
                out.push_str(&locale);
            } else {
                return err(format!("{{{name}}} is not known on this machine"));
            }
        }
        out.push_str(&text[last..]);
        Ok(out)
    }

    fn locale(&self, name: &str) -> Option<String> {
        let locale = self.raw.get("browser").and_then(|b| b.get_str("locale"))?;
        match name {
            "locale" => Some(locale.to_string()),
            "lang" => locale.split(['-', '_']).next().map(str::to_lowercase),
            _ => None,
        }
    }

    /// Every map of its actions that `is` takes, in the order the file is read in with what it extends: a command and an
    /// attachment are named by their number in it, from 0. What only holds words (a var, an account) holds no action.
    fn actions(&self, is: fn(&str, &Object) -> bool) -> Vec<&Object> {
        fn walk<'a>(key: &str, v: &'a Value, is: fn(&str, &Object) -> bool, out: &mut Vec<&'a Object>) {
            match v {
                Value::Array(list) => list.iter().for_each(|x| walk("", x, is, out)),
                Value::Object(o) => {
                    if is(key, o) {
                        out.push(o);
                    }
                    o.iter().filter(|(k, _)| k.as_str() != "vars").for_each(|(k, x)| walk(k, x, is, out));
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for (key, v) in self.raw.iter().filter(|(k, _)| !NO_ACTIONS.contains(&k.as_str())) {
            walk(key, v, is, &mut out);
        }
        out
    }

    /// The command a map writes, unless it writes none.
    fn argv(action: &Object) -> Option<&[Value]> {
        action.get("run")?.as_array().filter(|r| !r.is_empty()).map(|r| &r[..])
    }

    /// The attachment of a number, its command where a command writes it.
    ///
    /// # Errors
    /// When there is none of that number, or its command cannot be filled in.
    pub fn attached_by(&self, number: usize, walk: &Walk, kept: &Kept) -> Result<Option<Filled>, BindingError> {
        let action = self.attachment(number)?;
        Self::argv(action).map(|run| self.filled(action, run, walk, kept)).transpose()
    }

    fn attachment(&self, number: usize) -> Result<&Object, BindingError> {
        let found = self.actions(|key, _| key == "attach").get(number).copied();
        found.ok_or_else(|| BindingError(format!("{} has no attachment {number}", self.shown())))
    }

    /// The command of a number, filled in here from the checkout (D:cli-commands-stay-home): the engine gives the number,
    /// the scenario, the account and the walk's id, and no word of it.
    ///
    /// # Errors
    /// When there is no command of that number, or a placeholder in it is not known on this machine.
    pub fn command(&self, number: usize, walk: &Walk, kept: &Kept) -> Result<Filled, BindingError> {
        let found = self.actions(|_, action| Self::argv(action).is_some()).get(number).copied();
        match found.and_then(|action| Some((action, Self::argv(action)?))) {
            Some((action, run)) => self.filled(action, run, walk, kept),
            None => err(format!("{} has no command {number}", self.shown())),
        }
    }

    fn filled(&self, action: &Object, run: &[Value], walk: &Walk, kept: &Kept) -> Result<Filled, BindingError> {
        if !walk.is_sound() {
            return err("the walk's id is not one");
        }
        let mut secrets = BTreeSet::new();
        let mut argv = Vec::with_capacity(run.len());
        for word in run {
            argv.push(self.fill(&to_js_string(word), walk, kept, &mut secrets, 0)?);
        }
        // a program named by a path is the binding's own, from its root; a bare name is looked up on PATH
        if argv[0].contains('/') && !Path::new(&argv[0]).is_absolute() {
            argv[0] = normal(&self.root.join(&argv[0])).to_string_lossy().into_owned();
        }
        let expect = match action.get("expect") {
            Some(e) => Some(self.fill(&to_js_string(e), walk, kept, &mut secrets, 0)?),
            None => None,
        };
        let keep = action
            .get("keep")
            .and_then(Value::as_object)
            .map(|k| k.iter().filter(|(_, from)| from.as_str() == Some("stdout")).map(|(n, _)| n.clone()).collect())
            .unwrap_or_default();
        Ok(Filled { argv, expect, keep, secrets })
    }

    /// The fixtures the attachment of a number gives the page, each its file name and its bytes: inside the binding's folder
    /// alone, links followed (SPEC.md §7).
    ///
    /// # Errors
    /// When there is none of that number, one is outside the folder or missing, or they are larger than `most` together.
    pub fn fixtures(
        &self,
        number: usize,
        walk: &Walk,
        kept: &Kept,
        most: u64,
    ) -> Result<Vec<(String, Vec<u8>)>, BindingError> {
        if !walk.is_sound() {
            return err("the walk's id is not one");
        }
        let written: Vec<String> = match self.attachment(number)?.get("file") {
            Some(Value::String(one)) => vec![one.clone()],
            Some(Value::Array(list)) => list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            _ => return err(format!("{} attaches no file as its attachment {number}", self.shown())),
        };
        let folder = self.file.parent().unwrap_or(Path::new("/"));
        let folder = folder.canonicalize().map_err(|e| BindingError(format!("{}: {e}", folder.display())))?;
        let mut left = most;
        let mut out = Vec::new();
        for name in written {
            let name = self.fill(&name, walk, kept, &mut BTreeSet::new(), 0)?;
            let path = folder.join(&name);
            let real = path.canonicalize().map_err(|_| BindingError(format!("attach file {name} does not exist")))?;
            if !real.starts_with(&folder) || !real.is_file() {
                return err(format!("attach file {name} is outside the binding's folder"));
            }
            let size = real.metadata().map(|m| m.len()).unwrap_or(u64::MAX);
            left = left.checked_sub(size).ok_or_else(|| BindingError(format!("attach file {name} is too large")))?;
            let bytes = std::fs::read(&real).map_err(|e| BindingError(format!("attach file {name}: {e}")))?;
            let base = path.file_name().map_or_else(String::new, |f| f.to_string_lossy().into_owned());
            out.push((base, bytes));
        }
        Ok(out)
    }
}

/// `text` with none of `secrets` in it.
pub fn mask(text: &str, secrets: &BTreeSet<String>) -> String {
    // the longest first, so one that holds another leaves none of itself
    let mut by_length: Vec<&String> = secrets.iter().filter(|s| !s.is_empty()).collect();
    by_length.sort_by_key(|s| std::cmp::Reverse(s.len()));
    by_length.into_iter().fold(text.to_string(), |t, s| t.replace(s.as_str(), "•••"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    const BASE: &str = "schema: delurio-graph/0
kind: binding
flow: shop.pay
root: ..
apps: { web: http://localhost:5173/ }
accounts:
  buyer: { address: 'b-{walk}@shop.test', password: '{secret.BUYER}' }
  seller: { address: s@shop.test }
data:
  secret: { dotenv: secrets.env }
  made: { json: 'work/{walk}.json' }
vars: { plan: { name: basic }, host: '{web}/x' }
scenarios:
  fresh:
    given: {}
    as: buyer
    setup:
      - run: [./tools/seed.sh, '{address}', '{password}', '{plan.name}', '{host}']
        expect: ok
      - run: [node, -v]
        keep: { version: stdout }
";

    fn walk() -> Walk {
        Walk { scenario: Some("fresh".into()), acting: None, walk: "ab100".into() }
    }
    fn folder() -> Folder {
        Folder::with(&[
            ("bind/pay.binding.yaml", BASE),
            ("secrets.env", "# the test accounts\nBUYER='hunter 2'\nUNUSED=never\n"),
            ("work/ab100.json", r#"{"id": 12, "list": ["x"], "deep": {"a": true}}"#),
        ])
    }

    #[test]
    fn a_command_is_filled_in_from_the_checkout() {
        let f = folder();
        let b = Binding::read(&f.path("bind/pay.binding.yaml")).unwrap();
        let c = b.command(0, &walk(), &Kept::new()).unwrap();
        let program = f.path("tools/seed.sh").to_string_lossy().into_owned();
        assert_eq!(c.argv, [&program, "b-ab100@shop.test", "hunter 2", "basic", "http://localhost:5173/x"]);
        assert_eq!(c.expect.as_deref(), Some("ok"));
        assert_eq!(c.secrets, BTreeSet::from(["hunter 2".to_string()]));
        assert_eq!(b.command(1, &walk(), &Kept::new()).unwrap().keep, ["version"]);
    }

    #[test]
    fn only_a_number_of_a_command_runs_and_words_are_none() {
        let f = folder();
        f.write("bind/more.binding.yaml", "kind: binding\nflow: shop.pay\nextends: pay.binding.yaml\nvars: { x: { run: [touch, no] } }\nscenarios: { late: { given: {}, vars: { y: { run: [touch, no] } }, teardown: [{ run: [echo, third] }] } }\n");
        let b = Binding::read(&f.path("bind/more.binding.yaml")).unwrap();
        assert_eq!(b.command(2, &walk(), &Kept::new()).unwrap().argv, ["echo", "third"]);
        assert!(b.command(3, &walk(), &Kept::new()).is_err());
    }

    #[test]
    fn a_walk_s_id_that_is_not_one_reaches_no_command() {
        let f = folder();
        let b = Binding::read(&f.path("bind/pay.binding.yaml")).unwrap();
        for id in ["", "../../etc", "a b", "--flag", "$(id)", "abcdefghijklmnopq", "A1"] {
            let w = Walk { walk: id.into(), ..walk() };
            assert!(b.command(0, &w, &Kept::new()).is_err(), "{id}");
            assert!(b.value("secret.BUYER", &w).is_err(), "{id}");
        }
    }

    #[test]
    fn a_value_is_given_only_by_a_name_the_binding_uses() {
        let f = Folder::with(&[
            (
                "bind/pay.binding.yaml",
                &format!("{BASE}events: {{ GO: [{{ goto: '{{web}}/{{made.id}}/{{made.list.0}}/{{made.deep}}' }}] }}\n"),
            ),
            ("secrets.env", "BUYER='hunter 2'\nUNUSED=never\n"),
            ("work/ab100.json", r#"{"id": 12, "list": ["x"], "deep": {"a": true}}"#),
        ]);
        let b = Binding::read(&f.path("bind/pay.binding.yaml")).unwrap();
        assert_eq!(b.value("secret.BUYER", &walk()), Ok(Given { value: "hunter 2".into(), secret: true }));
        assert_eq!(b.value("made.id", &walk()), Ok(Given { value: "12".into(), secret: false }));
        assert_eq!(b.value("made.list.0", &walk()), Ok(Given { value: "x".into(), secret: false }));
        // not used, not a value, not of this machine, and an environment nothing in the binding names
        for name in ["secret.UNUSED", "made.deep", "web", "password", "env.PATH", "env.HOME"] {
            assert!(b.value(name, &walk()).is_err(), "{name}");
        }
        // what a walk's file does not hold yet is said with its file, and never with what another holds
        let other = Walk { walk: "zz900".into(), ..walk() };
        let said = b.value("made.id", &other).unwrap_err().0;
        assert!(said.contains("zz900.json") && said.contains("does not exist"), "{said}");
    }

    #[test]
    fn a_binding_that_extends_another_is_the_two_merged() {
        let f = folder();
        f.write("bind/pay.slow.binding.yaml", "kind: binding\nflow: shop.pay\nextends: pay.binding.yaml\napps: { api: http://localhost:81 }\ncommands: { timeout: 7 }\n");
        let b = Binding::read(&f.path("bind/pay.slow.binding.yaml")).unwrap();
        assert_eq!(b.apps().len(), 2);
        assert_eq!(b.files.len(), 2);
        assert_eq!(b.command_time().as_secs(), 7);
        assert_eq!(b.root, f.path(""));
        assert!(b.command(0, &walk(), &Kept::new()).is_ok());
        f.write("bind/loop.binding.yaml", "kind: binding\nflow: x\nextends: loop.binding.yaml\n");
        assert!(Binding::read(&f.path("bind/loop.binding.yaml")).unwrap_err().0.contains("extends itself"));
    }

    #[test]
    fn fixtures_stay_in_the_binding_s_folder() {
        let f = Folder::with(&[
            (
                "bind/b.binding.yaml",
                "kind: binding\nflow: x\nevents:\n  A: [{ attach: { label: File, file: [files/a.txt] } }]\n  B: [{ attach: { label: File, file: ../secrets.env } }]\n  C: [{ attach: { label: File, file: link.env } }]\n",
            ),
            ("bind/files/a.txt", "hello"),
            ("secrets.env", "A=b"),
        ]);
        #[cfg(unix)]
        std::os::unix::fs::symlink(f.path("secrets.env"), f.path("bind/link.env")).unwrap();
        let b = Binding::read(&f.path("bind/b.binding.yaml")).unwrap();
        let w = Walk { scenario: None, acting: None, walk: "a00".into() };
        assert_eq!(b.fixtures(0, &w, &Kept::new(), 10).unwrap(), [("a.txt".to_string(), b"hello".to_vec())]);
        assert!(b.fixtures(0, &w, &Kept::new(), 4).is_err());
        for e in [1, 2, 3] {
            assert!(b.fixtures(e, &w, &Kept::new(), 10).is_err(), "{e}");
        }
    }

    #[test]
    fn a_secret_that_holds_another_is_masked_whole() {
        let s = BTreeSet::from(["pass".to_string(), "password1".to_string(), String::new()]);
        assert_eq!(mask("a password1 pass", &s), "a ••• •••");
    }
}
