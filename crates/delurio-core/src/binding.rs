//! The bindings of a checkout (SPEC.md §7), read as data: which ones a replay of a flow walks the app by, and what each
//! has this machine do. `delurio replay` runs them, and the desktop app asks a person about them before it lets it. Both
//! read them here, so that what is asked about is what is run. Nothing here runs a command or reads a value.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use crate::check::graph_files;
use crate::js::{Object, Value, to_js_string};
use crate::sources;
use crate::yaml::read_yaml;

/// a `{placeholder}`, as the engine finds one
pub static PLACEHOLDER: LazyLock<Regex> =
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

/// those a navigation's binding merges besides
const MERGED_NAV: [&str; 3] = ["frames", "pages", "entries"];

/// the keys that hold no action: a map with `run` under one is words
const NO_ACTIONS: [&str; 6] = ["apps", "data", "vars", "accounts", "browser", "commands"];

/// the data source a binding need not declare: this process's own environment, `{env.NAME}`
pub const ENV: &str = "env";

/// how deep a placeholder's text may name others
pub const DEEPEST: usize = 8;

/// Why a binding, a value or a command of it cannot be had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingError(pub String);

impl fmt::Display for BindingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BindingError {}

fn err<T>(said: impl Into<String>) -> Result<T, BindingError> {
    Err(BindingError(said.into()))
}

/// a path a binding writes, from this folder, `~` being the person's own
pub fn expand(path: &str, from: &Path) -> PathBuf {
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

/// A file's text, read as the check reads one: never a pipe or a device that a link leads to, and nothing too large.
fn read_text(file: &Path) -> std::io::Result<String> {
    sources::read_to_string(file.to_str().ok_or(std::io::ErrorKind::InvalidFilename)?)
}

/// The path a binding writes under a key. Another scalar is refused: one reader would take `1` for a file's name, and
/// another for none.
fn path_of<'a>(raw: &'a Object, key: &str, shown: &std::path::Display<'_>) -> Result<Option<&'a str>, BindingError> {
    match raw.get(key) {
        None => Ok(None),
        Some(Value::String(path)) => Ok(Some(path)),
        Some(_) => err(format!("{shown}: {key} is a path, written as a text")),
    }
}

fn read_raw(file: &Path, is_nav: bool, seen: &mut Vec<PathBuf>) -> Result<Object, BindingError> {
    let shown = file.display();
    if seen.iter().any(|s| s == file) {
        return err(format!("{shown} extends itself"));
    }
    seen.push(file.to_path_buf());
    let text = read_text(file).map_err(|e| BindingError(format!("{shown} cannot be read: {e}")))?;
    let value = read_yaml(&text).map_err(|e| BindingError(format!("{shown}: not YAML: {}", e.first_line())))?;
    let Value::Object(mut raw) = value else { return err(format!("{shown} is not a binding")) };
    if raw.get("kind").and_then(Value::as_str) != Some("binding") {
        return err(format!("{shown} is not a binding (kind: binding is missing)"));
    }
    let folder = file.parent().unwrap_or(Path::new("/"));
    if let Some(root) = path_of(&raw, "root", &shown)? {
        let root = expand(root, folder).to_string_lossy().into_owned();
        raw.insert("root", Value::String(root));
    }
    let Some(extends) = path_of(&raw, "extends", &shown)?.map(str::to_string) else { return Ok(raw) };
    let base = read_raw(&normal(&folder.join(extends)), is_nav, seen)?;
    let mut out = base.clone();
    for (k, v) in raw.iter() {
        let merged =
            match (MERGED.contains(&k.as_str()) || (is_nav && MERGED_NAV.contains(&k.as_str())), base.get(k), v) {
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

/// every map under `v` that `is` takes, in the order the file is read in, one before those within it, and none under a key
/// named `passed`
fn maps<'a>(key: &str, v: &'a Value, is: fn(&str, &Object) -> bool, passed: Option<&str>, out: &mut Vec<&'a Object>) {
    match v {
        Value::Array(list) => list.iter().for_each(|x| maps("", x, is, passed, out)),
        Value::Object(o) => {
            if is(key, o) {
                out.push(o);
            }
            o.iter().filter(|(k, _)| Some(k.as_str()) != passed).for_each(|(k, x)| maps(k, x, is, passed, out));
        }
        _ => {}
    }
}

/// The command a map writes, unless it writes none.
pub fn argv(action: &Object) -> Option<&[Value]> {
    action.get("run")?.as_array().filter(|r| !r.is_empty()).map(|r| &r[..])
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
    /// what it writes, merged with what it extends
    pub raw: Object,
}

impl Binding {
    /// The binding at `file`, with every binding it extends.
    ///
    /// # Errors
    /// When a file cannot be read, is no binding, or names no flow.
    pub fn read(file: &Path) -> Result<Self, BindingError> {
        let mut files = Vec::new();
        let raw = read_raw(file, false, &mut files)?;
        let Some(flow) = raw.get("flow").and_then(Value::as_str).map(str::to_string) else {
            return err(format!("{} names no flow", file.display()));
        };
        Ok(Self::of(file, files, flow, raw))
    }

    fn of(file: &Path, files: Vec<PathBuf>, flow: String, raw: Object) -> Self {
        let root = raw
            .get("root")
            .and_then(Value::as_str)
            .map_or_else(|| file.parent().unwrap_or(Path::new("/")).to_path_buf(), PathBuf::from);
        Self { file: file.to_path_buf(), files, flow, root, raw }
    }

    /// The binding of a navigation that this one comes in through. The engine finds the way in by it with this one's own
    /// values and from its root, so it is given as this one with the navigation's frames, pages and entries.
    fn with_nav(&self, file: &Path) -> Result<Self, BindingError> {
        let mut files = Vec::new();
        let nav = read_raw(file, true, &mut files)?;
        let mut raw = self.raw.clone();
        for key in MERGED_NAV {
            if let Some(v) = nav.get(key) {
                raw.insert(key, v.clone());
            }
        }
        let mut apps = raw.get("apps").and_then(Value::as_object).cloned().unwrap_or_default();
        for (name, url) in nav.get("apps").and_then(Value::as_object).into_iter().flatten() {
            // both may be opened, whichever a name is of
            let name = if apps.contains_key(name) { format!("{name} of {}", file.display()) } else { name.clone() };
            apps.insert(name, url.clone());
        }
        raw.insert("apps", Value::Object(apps));
        Ok(Self { file: self.file.clone(), files, flow: self.flow.clone(), root: self.root.clone(), raw })
    }

    /// Every placeholder it writes anywhere.
    pub fn placeholders(&self) -> BTreeSet<String> {
        let mut used = BTreeSet::new();
        for v in self.raw.values() {
            strings(v, &mut |s| {
                used.extend(PLACEHOLDER.captures_iter(s).map(|c| c[1].to_string()));
            });
        }
        used
    }

    /// The addresses of its apps, as written.
    pub fn apps(&self) -> Vec<(String, String)> {
        let apps = self.raw.get("apps").and_then(Value::as_object);
        apps.map(|a| a.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
            .unwrap_or_default()
    }

    /// Whether `name` is of this machine alone: a value of a data source, or `env.<NAME>`.
    pub fn source(&self, name: &str) -> Option<(&str, Option<&Value>)> {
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

    /// What the binding itself gives a name: the acting account's `account.<field>`, a var, an account's field.
    ///
    /// # Errors
    /// When the name is of a var that has no such value.
    pub fn own(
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

    /// What the browser's language gives `{locale}` and `{lang}`.
    pub fn locale(&self, name: &str) -> Option<String> {
        let locale = self.raw.get("browser").and_then(|b| b.get_str("locale"))?;
        match name {
            "locale" => Some(locale.to_string()),
            "lang" => locale.split(['-', '_']).next().map(str::to_lowercase),
            _ => None,
        }
    }

    /// Every map of its actions that `is` takes, in the order the file is read in with what it extends: a command and an
    /// attachment are named by their number in it, from 0. What only holds words (a var, an account) holds no action.
    pub fn actions(&self, is: fn(&str, &Object) -> bool) -> Vec<&Object> {
        let mut out = Vec::new();
        for (key, v) in self.raw.iter().filter(|(k, _)| !NO_ACTIONS.contains(&k.as_str())) {
            // the number of each is counted alike by the engine, which passes over every `vars`
            maps(key, v, is, Some("vars"), &mut out);
        }
        out
    }

    /// Everything of it that may hold an action, each with the scenario it is of where it is of one. Of a scenario only
    /// its own `vars` are words: a state or a node may be called that too.
    fn parts(&self) -> Vec<(&str, &Value, Option<&Value>)> {
        let mut out = Vec::new();
        for (key, v) in self.raw.iter().filter(|(k, _)| !NO_ACTIONS.contains(&k.as_str())) {
            match v.as_object().filter(|_| key == "scenarios") {
                Some(all) => {
                    for scenario in all.values() {
                        let parts = scenario.as_object().into_iter().flatten().filter(|(k, _)| k.as_str() != "vars");
                        out.extend(parts.map(|(k, v)| (k.as_str(), v, Some(scenario))));
                    }
                }
                None => out.push((key.as_str(), v, None)),
            }
        }
        out
    }

    /// `text` with all that the binding itself writes for its placeholders. Those of this machine, of the walk and of a
    /// command's output stay as they are written. So does a name in `later`, which a command may give meanwhile.
    fn written(
        &self,
        text: &str,
        scenario: Option<&Value>,
        account: Option<&Value>,
        later: &BTreeSet<&str>,
        depth: usize,
    ) -> String {
        if depth > DEEPEST {
            return text.to_string();
        }
        let filled = PLACEHOLDER.replace_all(text, |found: &regex::Captures<'_>| {
            let name = &found[1];
            if name == "walk" || later.contains(name) {
                return found[0].to_string();
            }
            if let Ok(Some(own)) = self.own(name, scenario, account) {
                return self.written(&own, scenario, account, later, depth + 1);
            }
            let app = self.raw.get("apps").and_then(|a| a.get_str(name)).map(|a| a.trim_end_matches('/').to_string());
            app.or_else(|| self.locale(name).filter(|_| self.source(name).is_none())).unwrap_or_else(|| found[0].into())
        });
        filled.into_owned()
    }

    /// Adds what it has this machine do. `entering` are the scenarios of the bindings that come in through this one: their
    /// vars and their person fill its placeholders too. `beside` is every placeholder of the bindings it is walked with.
    fn does_into(&self, entering: &[&Value], beside: &BTreeSet<String>, out: &mut Does) {
        let scenarios = self.scenarios();
        let accounts = self.raw.get("accounts").and_then(Value::as_object);
        // which person acts is the engine's to say, step by step: a command is told for each there is
        let accounts: Vec<Option<&Value>> = match accounts.map(|a| a.values().map(Some).collect::<Vec<_>>()) {
            Some(all) if !all.is_empty() => all,
            _ => vec![None],
        };
        // what a command keeps of its output stands for its name from then on
        let mut keeps = Vec::new();
        for (key, v, _) in self.parts() {
            maps(key, v, |_, action| action.get("keep").is_some(), None, &mut keeps);
        }
        let keeps = keeps.into_iter().filter_map(|a| a.get("keep").and_then(Value::as_object));
        let kept: BTreeSet<&str> = keeps.flat_map(|k| k.keys().map(String::as_str)).collect();
        let none = BTreeSet::new();
        let fills = |words: &[&Value], scenario: Option<&Value>| -> BTreeSet<Vec<String>> {
            let words: Vec<String> = words.iter().map(|w| to_js_string(w)).collect();
            if !words.iter().any(|w| PLACEHOLDER.is_match(w)) {
                return BTreeSet::from([words]);
            }
            let each = accounts.iter().flat_map(|account| [(account, &none), (account, &kept)]);
            each.map(|(account, later)| {
                words.iter().map(|w| self.written(w, scenario, *account, later, 0)).collect::<Vec<_>>()
            })
            .collect()
        };
        let mut told = |v: &Value, key: &str, scenarios: &[Option<&Value>]| {
            let mut found = Vec::new();
            maps(key, v, |_, action| argv(action).is_some(), None, &mut found);
            for run in found.into_iter().filter_map(argv) {
                let words: Vec<&Value> = run.iter().collect();
                for mut argv in scenarios.iter().flat_map(|s| fills(&words, *s)) {
                    // a program named by a path is the binding's own, from its root
                    if argv[0].contains('/') && !Path::new(&argv[0]).is_absolute() {
                        argv[0] = normal(&self.root.join(&argv[0])).to_string_lossy().into_owned();
                    }
                    out.runs.insert(Command { root: self.root.clone(), argv });
                }
            }
            let mut found = Vec::new();
            maps(key, v, |key, attach| key == "attach" && attach.get("file").is_some(), None, &mut found);
            for file in found.into_iter().filter_map(|attach| attach.get("file")) {
                let files: Vec<&Value> = file.as_array().map_or_else(|| vec![file], |list| list.iter().collect());
                let folder = self.file.parent().unwrap_or(Path::new("/"));
                for name in scenarios.iter().flat_map(|s| fills(&files, *s)).flatten() {
                    out.reads.insert(Read::File(normal(&folder.join(name))));
                }
            }
        };
        let any: Vec<Option<&Value>> = scenarios.iter().chain(entering).copied().map(Some).collect();
        let any = if any.is_empty() { vec![None] } else { any };
        for (key, v, scenario) in self.parts() {
            match scenario {
                // a scenario's own actions are of that one alone
                Some(_) => told(v, key, &[scenario]),
                None => told(v, key, &any),
            }
        }
        out.reaches.extend(self.apps().into_iter().map(|(_, url)| url));
        // what comes in through it is filled with its data too, and what it draws
        for name in self.placeholders().iter().chain(beside) {
            let Some((_, source)) = self.source(name) else { continue };
            let value = name.split_once('.').map_or("", |(_, value)| value).to_string();
            out.reads.insert(match source {
                None => Read::Environment(value),
                Some(source) => match source.get_str("dotenv").or_else(|| source.get_str("json")) {
                    Some(file) => Read::Value { file: expand(file, &self.root), name: value },
                    // the replay refuses such a source: nothing is read from it
                    None => continue,
                },
            });
        }
        // each source is read whole as a walk starts, whether a value of it is used or not
        for source in self.raw.get("data").and_then(Value::as_object).into_iter().flat_map(Object::values) {
            let Some(file) = source.get_str("dotenv").or_else(|| source.get_str("json")) else { continue };
            let file = expand(file, &self.root);
            if !out.reads.iter().any(|read| matches!(read, Read::Value { file: known, .. } if *known == file)) {
                out.reads.insert(Read::File(file));
            }
        }
    }

    /// The bindings this one goes through, each with whether it is a navigation's: of the page or the flow it comes in
    /// from (`enter`), and of a flow that a node draws (`draws`).
    fn through(&self) -> Vec<(PathBuf, bool)> {
        let folder = self.file.parent().unwrap_or(Path::new("/"));
        let mut found = Vec::new();
        for (key, v, _) in self.parts() {
            maps(key, v, |_, map| map.get("bind").is_some(), None, &mut found);
        }
        let binds = found.into_iter().filter_map(|map| Some((map.get("bind")?.as_str()?, map.contains_key("nav"))));
        let binds = binds.filter(|(bind, _)| !bind.is_empty());
        binds.map(|(bind, is_nav)| (normal(&folder.join(bind)), is_nav)).collect()
    }

    fn scenarios(&self) -> Vec<&Value> {
        self.raw.get("scenarios").and_then(Value::as_object).map(|all| all.values().collect()).unwrap_or_default()
    }
}

/// A command a binding runs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Command {
    /// the folder it runs in, absolute
    pub root: PathBuf,
    /// the program and its arguments. What is known only as it runs is its `{placeholder}`.
    pub argv: Vec<String>,
}

/// Something a binding reads from this machine and gives to the app or to a command.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Read {
    /// a variable of the environment, by its name
    Environment(String),
    /// a value of a file
    Value {
        /// the file, absolute; `{walk}` in it is the walk's id
        file: PathBuf,
        /// the value's name in it
        name: String,
    },
    /// a whole file, which the app is given
    File(PathBuf),
}

/// What a replay of some bindings has this machine do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Does {
    /// every command it may run
    pub runs: BTreeSet<Command>,
    /// every app the browser may open, as its binding writes it
    pub reaches: BTreeSet<String>,
    /// everything it may read
    pub reads: BTreeSet<Read>,
    /// every binding it is written in, those extended and those gone through among them, absolute
    pub files: BTreeSet<PathBuf>,
}

/// What a replay of these bindings has this machine do. Everything it may do is in it: where the engine chooses, all
/// that it may choose.
///
/// # Errors
/// When a binding that one of them goes through cannot be read: what it would do is then not known.
pub fn does<'a>(bindings: impl IntoIterator<Item = &'a Binding>) -> Result<Does, BindingError> {
    let mut out = Does::default();
    for binding in bindings {
        let mut read = vec![binding.clone()];
        let mut at = 0;
        while let Some(from) = read.get(at).cloned() {
            at += 1;
            for (file, is_nav) in from.through() {
                if is_nav {
                    // what it has of its own goes nowhere further
                    if !read.iter().any(|known| known.file == from.file && known.files.first() == Some(&file)) {
                        read.push(from.with_nav(&file)?);
                    }
                } else if read.iter().all(|known| known.files.first() != Some(&file)) {
                    read.push(Binding::read(&file)?);
                }
            }
        }
        let beside: BTreeSet<String> = read.iter().flat_map(Binding::placeholders).collect();
        for (at, one) in read.iter().enumerate() {
            out.files.extend(one.files.iter().cloned());
            // a scenario walks the bindings it comes in through with its own vars
            let others = read.iter().enumerate().filter(|(other, _)| at != 0 && *other != at);
            let entering: Vec<&Value> = others.flat_map(|(_, other)| other.scenarios()).collect();
            one.does_into(&entering, &beside, &mut out);
        }
    }
    Ok(out)
}

/// Each flow of these graph folders, by its id, with its folder.
///
/// # Errors
/// When a `flow.yaml` cannot be read.
pub fn flows_in(graphs: &[PathBuf], root: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut all = Vec::new();
    for folder in graphs {
        let mut found = Vec::new();
        graph_files(&folder.to_string_lossy(), &mut found);
        all.extend(found.into_iter().map(PathBuf::from));
    }
    let mut at_flow = BTreeMap::new();
    for file in all.iter().filter(|f| f.file_name().is_some_and(|n| n == "flow.yaml")) {
        let text = read_text(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let doc = read_yaml(&text).map_err(|e| format!("{}: {}", file.display(), e.first_line()))?;
        if let Some(id) = doc.get("id").and_then(Value::as_str) {
            at_flow.insert(id.to_string(), file.parent().unwrap_or(root).to_path_buf());
        }
    }
    Ok(at_flow)
}

/// The `.yaml` files of a folder and of all within it, but those of a hidden folder and of `node_modules`.
///
/// # Errors
/// When a folder cannot be read.
pub fn yaml_files(folder: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let read = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        // a link is not followed: it may lead out of the checkout
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && !name.starts_with('.') && name != "node_modules" {
            yaml_files(&entry.path(), out)?;
        } else if kind.is_file() && name.ends_with(".yaml") {
            out.push(entry.path());
        }
    }
    Ok(())
}

/// The bindings in these folders of the flows `at_flow` has, by their files: of those named in `flows`, or of all.
///
/// # Errors
/// When a folder, or a binding of one of these flows, cannot be read.
pub fn bindings_in<'a>(
    folders: impl IntoIterator<Item = &'a PathBuf>,
    at_flow: &BTreeMap<String, PathBuf>,
    flows: &[String],
) -> Result<BTreeMap<PathBuf, Binding>, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for folder in folders {
        yaml_files(folder, &mut candidates)?;
    }
    let mut chosen: BTreeMap<PathBuf, Binding> = BTreeMap::new();
    for file in candidates {
        let Ok(text) = read_text(&file) else { continue };
        let Ok(doc) = read_yaml(&text) else { continue };
        // one that names no flow, or none of these graphs, is there for others to extend
        let of = doc.get("flow").and_then(Value::as_str);
        let is_binding = doc.get("kind").and_then(Value::as_str) == Some("binding");
        let extends = doc.get("extends").is_some();
        if !is_binding || (of.is_none() && !extends) || of.is_some_and(|f| !at_flow.contains_key(f)) {
            continue;
        }
        let binding = match Binding::read(&normal(&file)) {
            Ok(b) => b,
            Err(_) if of.is_none() => continue,
            Err(e) => return Err(e.0),
        };
        if at_flow.contains_key(&binding.flow) && (flows.is_empty() || flows.contains(&binding.flow)) {
            chosen.insert(binding.file.clone(), binding);
        }
    }
    Ok(chosen)
}

/// Leaves of the bindings those that no other one extends, as the panel does: a base is walked through what extends it,
/// and no result comes for it alone. The flows left with none are given.
pub fn only_walked(chosen: &mut BTreeMap<PathBuf, Binding>) -> Vec<String> {
    let extended: HashSet<PathBuf> = chosen.values().flat_map(|b| b.files.iter().skip(1).cloned()).collect();
    let before: BTreeSet<String> = chosen.values().map(|b| b.flow.clone()).collect();
    chosen.retain(|file, _| !extended.contains(file));
    before.into_iter().filter(|f| !chosen.values().any(|b| b.flow == *f)).collect()
}

/// The name each binding's report goes by: its flow, or its own file's name too where a flow has several.
pub fn report_names(chosen: &BTreeMap<PathBuf, Binding>) -> BTreeMap<PathBuf, String> {
    let name = |binding: &Binding| {
        let several = chosen.values().filter(|b| b.flow == binding.flow).count() > 1;
        let file = binding.file.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let own = file.trim_end_matches(".yaml").trim_end_matches(".binding").to_string();
        if several { format!("{} ({own})", binding.flow) } else { binding.flow.clone() }
    };
    chosen.iter().map(|(file, binding)| (file.clone(), name(binding))).collect()
}

/// The folder a flow's reports go in: the letters a name may hold on every system.
pub fn report_folder(name: &str) -> String {
    let safe: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    let safe = safe.trim_matches(['.', '_']).to_string();
    if safe.is_empty() { "flow".into() } else { safe }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of files, removed at the end of its test.
    struct Folder(PathBuf);

    impl Folder {
        fn with(name: &str, files: &[(&str, &str)]) -> Self {
            let root = std::env::temp_dir().join(format!("delurio-binding-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let folder = Self(root.canonicalize().unwrap());
            for (name, text) in files {
                let path = folder.0.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            folder
        }
        fn does(&self, binding: &str) -> Does {
            does([&Binding::read(&self.0.join(binding)).unwrap()]).unwrap()
        }
        /// each command, its program from this folder
        fn runs(&self, binding: &str) -> Vec<String> {
            let root = format!("{}/", self.0.display());
            self.does(binding).runs.iter().map(|run| run.argv.join(" ").replace(&root, "./")).collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_command_is_told_with_the_values_the_binding_gives_it() {
        let f = Folder::with(
            "values",
            &[(
                "binding.yaml",
                "kind: binding
flow: shop.pay
apps: { api: 'http://localhost:81/' }
vars: { cart: full, to: '{api}/reset' }
accounts: { ali: { mail: ali@example.com }, ece: { mail: ece@example.com } }
scenarios:
  paid: { vars: { card: '4242' }, before: [{ run: [tools/pay.sh, '{card}', '{walk}'] }] }
  refused: { vars: { card: '4000' } }
states:
  idle: { before: [{ run: [curl, '{to}'] }, { run: [mail, '{account.mail}'] }] }
events:
  PAY: [{ run: [charge, '{card}', '{db.key}'] }]
data: { db: { dotenv: .env } }
",
            )],
        );
        assert_eq!(
            f.runs("binding.yaml"),
            [
                "./tools/pay.sh 4242 {walk}",
                "charge 4000 {db.key}",
                "charge 4242 {db.key}",
                "curl http://localhost:81/reset",
                "mail ali@example.com",
                "mail ece@example.com",
            ]
        );
    }

    #[test]
    fn a_name_a_command_keeps_is_told_as_it_may_be_either_way() {
        let f = Folder::with(
            "kept",
            &[(
                "binding.yaml",
                "kind: binding
flow: shop.pay
vars: { id: one }
states:
  idle: { before: [{ run: [make], keep: { id: stdout } }, { run: [drop, '{id}'] }] }
",
            )],
        );
        assert_eq!(f.runs("binding.yaml"), ["drop one", "drop {id}", "make"]);
    }

    #[test]
    fn what_is_read_and_reached_is_told_by_name() {
        let f = Folder::with(
            "reads",
            &[(
                "test/binding.yaml",
                "kind: binding
flow: shop.pay
root: ..
apps: { web: 'http://localhost:5173' }
data: { db: { dotenv: .env }, made: { json: 'out/{walk}.json' } }
states:
  idle: { before: [{ fill: '{db.PASSWORD} {made.id} {env.TOKEN}' }] }
events:
  ADD: [{ attach: { file: [photo.png] } }, { attach: { run: [draw, x] } }]
",
            )],
        );
        let does = f.does("test/binding.yaml");
        assert_eq!(does.reaches, BTreeSet::from(["http://localhost:5173".to_string()]));
        let value = |file: &str, name: &str| Read::Value { file: f.0.join(file), name: name.into() };
        assert_eq!(
            does.reads,
            BTreeSet::from([
                Read::Environment("TOKEN".into()),
                value(".env", "PASSWORD"),
                value("out/{walk}.json", "id"),
                Read::File(f.0.join("test/photo.png")),
            ])
        );
        assert_eq!(does.runs, BTreeSet::from([Command { root: f.0.clone(), argv: vec!["draw".into(), "x".into()] }]));
    }

    #[test]
    fn the_bindings_it_goes_through_are_told_too() {
        let other = "kind: binding
flow: shop.cart
apps: { cart: 'http://localhost:82' }
states: { open: { before: [{ run: [seed, '{who}'] }] } }
";
        let f = Folder::with(
            "through",
            &[
                (
                    "binding.yaml",
                    "kind: binding
flow: shop.pay
scenarios:
  paid: { vars: { who: ali }, enter: { flow: cart, bind: cart/binding.yaml } }
nodes:
  sheet: { draws: { flow: sheet, bind: sheet.yaml } }
",
                ),
                ("cart/binding.yaml", other),
                ("sheet.yaml", "kind: binding\nflow: shop.sheet\nextends: base.yaml\n"),
                ("base.yaml", "kind: binding\nstates: { a: { before: [{ run: [base] }] } }\n"),
            ],
        );
        assert_eq!(f.runs("binding.yaml"), ["base", "seed ali"]);
        let does_it = f.does("binding.yaml");
        assert_eq!(does_it.reaches, BTreeSet::from(["http://localhost:82".to_string()]));
        assert_eq!(does_it.files.len(), 4);

        std::fs::remove_file(f.0.join("sheet.yaml")).unwrap();
        let binding = Binding::read(&f.0.join("binding.yaml")).unwrap();
        assert!(does([&binding]).unwrap_err().0.contains("sheet.yaml cannot be read"));
    }

    #[test]
    fn a_state_or_a_node_called_vars_hides_nothing() {
        let f = Folder::with(
            "vars",
            &[
                (
                    "binding.yaml",
                    "kind: binding
flow: shop.pay
scenarios:
  vars: { setup: [{ run: [one] }], enter: { flow: cart, bind: cart.yaml } }
states: { vars: { before: [{ run: [two] }] } }
nodes: { vars: { draws: { flow: sheet, bind: sheet.yaml } } }
",
                ),
                ("cart.yaml", "kind: binding\nflow: shop.cart\nsignIn: [{ run: [three] }]\n"),
                ("sheet.yaml", "kind: binding\nflow: shop.sheet\nsignIn: [{ run: [four] }]\n"),
            ],
        );
        assert_eq!(f.runs("binding.yaml"), ["four", "one", "three", "two"]);
    }

    #[test]
    fn a_path_that_is_no_text_is_refused() {
        for key in ["extends", "root"] {
            for written in ["1", "true", "null", "[a]"] {
                let binding = format!("kind: binding\nflow: shop.pay\n{key}: {written}\n");
                let f = Folder::with("path", &[("binding.yaml", &binding), ("1", "kind: binding\n")]);
                let why = Binding::read(&f.0.join("binding.yaml")).unwrap_err().0;
                assert!(why.contains(&format!("{key} is a path")), "{why}");
            }
        }
    }

    #[test]
    fn a_value_is_told_by_the_file_of_the_binding_it_is_filled_in() {
        let f = Folder::with(
            "filled",
            &[
                (
                    "binding.yaml",
                    "kind: binding
flow: shop.pay
scenarios: { paid: { vars: { who: '{db.SECRET}' }, enter: { flow: cart, bind: cart/binding.yaml } } }
data: { more: { json: more.json } }
",
                ),
                (
                    "cart/binding.yaml",
                    "kind: binding
flow: shop.cart
data: { db: { dotenv: .env } }
states: { open: { before: [{ fill: { label: Who, value: '{who}' } }] } }
",
                ),
            ],
        );
        assert_eq!(
            f.does("binding.yaml").reads,
            BTreeSet::from([
                Read::Value { file: f.0.join("cart/.env"), name: "SECRET".into() },
                // read, though nothing of it is used
                Read::File(f.0.join("more.json")),
            ])
        );
    }

    #[test]
    fn a_way_in_by_the_navigation_is_told_as_this_bindings_own() {
        let f = Folder::with(
            "nav",
            &[
                (
                    "pay/binding.yaml",
                    "kind: binding
flow: shop.pay
data: { db: { dotenv: .env } }
scenarios: { paid: { vars: { who: ali }, enter: { nav: ../nav, bind: ../nav/binding.yaml, entry: a->b } } }
",
                ),
                (
                    "nav/binding.yaml",
                    "kind: binding
nav: shop.nav
extends: base.yaml
apps: { web: 'http://localhost:83' }
entries: { a->b: { name: '{db.NAME}' } }
",
                ),
                ("nav/base.yaml", "kind: binding\nframes: { top: { user: { open: [{ run: [./menu, '{who}'] }] } } }\n"),
            ],
        );
        let does = f.does("pay/binding.yaml");
        let argv = vec![f.0.join("pay/menu").display().to_string(), "ali".to_string()];
        assert_eq!(does.runs, BTreeSet::from([Command { root: f.0.join("pay"), argv }]));
        assert_eq!(does.reaches, BTreeSet::from(["http://localhost:83".to_string()]));
        assert_eq!(does.reads, BTreeSet::from([Read::Value { file: f.0.join("pay/.env"), name: "NAME".into() }]));
        assert_eq!(does.files.len(), 3);
    }

    #[test]
    fn words_are_no_command() {
        let f = Folder::with(
            "words",
            &[(
                "binding.yaml",
                "kind: binding
flow: shop.pay
vars: { a: { run: [no] } }
accounts: { ali: { run: [no] } }
scenarios: { one: { vars: { b: { run: [no] } } } }
states: { idle: { before: [{ run: [] }] } }
",
            )],
        );
        assert_eq!(f.runs("binding.yaml"), [""; 0]);
    }
}
