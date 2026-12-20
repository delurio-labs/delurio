// K5's second half (the desktop editor's plan, §13: "a wrong definition on graphs/"): every place a graph gives or names
// an id goes to where the graph gives it, and to nowhere else. The answer is held to one read apart from the index: the
// files' values as delurio-core reads them, each name followed as the files say (a screen's states are those of the
// flow its `flow:` names, a domain's actions those of the files whose `id` is the one its flow's `domain:` names, a
// catalog key is the catalog's its screen's `catalog:` names), and each place found by `yaml::key_at`, which places the
// check's own findings. On the CLI's examples, and by hand on delurio's graphs (DELURIO_K5_ROOT).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use delurio_core::js::Value;
use delurio_core::nodepath::{self, normalize};
use delurio_core::schemas::{SchemaKind, schema_kind_of};
use delurio_core::yaml;
use delurio_lang::find::definition;
use delurio_lang::index::{self, Index, Kind, Role, Symbol};
use delurio_lang::t0::T0;
use delurio_lang::workspace::{Snapshot, Workspace};

/// the graph files' texts and values, and their ids
struct Graphs {
    texts: HashMap<String, Arc<str>>,
    values: HashMap<String, Value>,
    /// a flow's id: its flow.yaml
    flows: HashMap<String, String>,
    /// a domain's id: its files, domain.yaml first, then by name
    domains: HashMap<String, Vec<String>>,
    /// a flow's id: its screens
    uis: HashMap<String, Vec<String>>,
    /// a nav's id: its files (nav.yaml, and the generated file it extends)
    navs: HashMap<String, Vec<String>>,
}

impl Graphs {
    fn read(snap: &Snapshot, files: &[String]) -> Graphs {
        let mut g = Graphs {
            texts: HashMap::new(),
            values: HashMap::new(),
            flows: HashMap::new(),
            domains: HashMap::new(),
            uis: HashMap::new(),
            navs: HashMap::new(),
        };
        for f in files {
            let Some(text) = snap.text(f) else { continue };
            let Ok(value) = yaml::read_yaml(&text) else { continue };
            let kind = snap.reading(|| schema_kind_of(f));
            let id = value.get_str("id").map(String::from);
            match (kind, id) {
                (Some(SchemaKind::Flow), Some(id)) => {
                    g.flows.insert(id, f.clone());
                }
                (Some(SchemaKind::Domain), Some(id)) => g.domains.entry(id).or_default().push(f.clone()),
                (Some(SchemaKind::Nav), Some(id)) => g.navs.entry(id).or_default().push(f.clone()),
                (Some(SchemaKind::Ui), _) => {
                    if let Some(flow) = value.get_str("flow") {
                        g.uis.entry(flow.to_string()).or_default().push(f.clone());
                    }
                }
                _ => {}
            }
            g.texts.insert(f.clone(), text);
            g.values.insert(f.clone(), value);
        }
        for files in g.domains.values_mut() {
            files.sort_by_key(|f| (nodepath::basename(f) != "domain.yaml", f.clone()));
        }
        g
    }

    fn value(&self, f: &str) -> Option<&Value> {
        self.values.get(f)
    }

    /// the line of the key at a path of keys in a file, as the check places it
    fn line(&self, f: &str, path: &[&str]) -> (String, usize) {
        (f.to_string(), yaml::key_at(&self.texts[f], path).line)
    }

    /// the flow a file names or is: a flow itself, the one a screen's, a tutorial's or a binding's `flow:` names, the
    /// one whose id a needs file has
    fn flow_of(&self, f: &str) -> Option<&str> {
        let v = self.value(f)?;
        let id = match nodepath::basename(f).as_str() {
            "flow.yaml" => return self.values.get_key_value(f).map(|(k, _)| k.as_str()),
            "ui.yaml" | "tutorial.yaml" => v.get_str("flow")?,
            "needs.yaml" => v.get_str("id")?,
            _ if v.get_str("kind") == Some("binding") => v.get_str("flow")?,
            _ => return None,
        };
        self.flows.get(id).map(String::as_str)
    }

    /// the files of the nav a file is or binds: a nav's own, the one a binding's `nav:` names
    fn nav_of(&self, f: &str) -> Vec<String> {
        let Some(v) = self.value(f) else { return Vec::new() };
        match v.get_str("kind") {
            Some("binding") => v.get_str("nav").and_then(|id| self.navs.get(id)).cloned().unwrap_or_default(),
            _ => vec![f.to_string()],
        }
    }

    /// whether a binding's `effects` has the key: by effect, or by the action a state invokes
    fn binding_effect(&self, f: &str, name: &str) -> bool {
        self.value(f).is_some_and(|v| {
            v.get_str("kind") == Some("binding") && v.get_object("effects").is_some_and(|e| e.get(name).is_some())
        })
    }

    /// the domain a file names or is part of: a domain file's own, the one its flow names
    fn domain_of(&self, f: &str) -> Option<&[String]> {
        let v = self.value(f)?;
        if v.get_str("kind") == Some("domain") {
            return self.domains.get(v.get_str("id")?).map(Vec::as_slice);
        }
        let flow = self.flow_of(f)?;
        let id = self.value(flow)?.get_str("domain")?;
        self.domains.get(id).map(Vec::as_slice)
    }

    /// where the name a symbol has is given, as the files say: each place's file and line
    fn given(&self, f: &str, s: &Symbol) -> Vec<(String, usize)> {
        let name = &*s.name;
        let has = |v: &Value, keys: &[&str]| keys.iter().try_fold(v, |v, k| v.get(k)).is_some();
        let mut out = Vec::new();
        match s.kind {
            Kind::State | Kind::Event | Kind::Guard | Kind::Variable | Kind::Name | Kind::Effect => {
                let Some(flow) = self.flow_of(f) else { return out };
                let v = &self.values[flow];
                match s.kind {
                    Kind::State if has(v, &["states", name]) => out.push(self.line(flow, &["states", name])),
                    Kind::Event => {
                        for (state, st) in v.get_object("states").into_iter().flat_map(|o| o.iter()) {
                            if has(st, &["on", name]) {
                                out.push(self.line(flow, &["states", state, "on", name]));
                            }
                        }
                    }
                    Kind::Guard | Kind::Variable | Kind::Name => {
                        for section in ["guards", "context"] {
                            if has(v, &[section, name]) {
                                out.push(self.line(flow, &[section, name]));
                            }
                        }
                    }
                    Kind::Effect if has(v, &["effects", name]) => out.push(self.line(flow, &["effects", name])),
                    // a binding's `effects` names an effect, else the action a state invokes
                    Kind::Effect if self.binding_effect(f, name) => out = self.actions(f, name),
                    _ => {}
                }
            }
            Kind::Node => {
                let Some(flow) = self.flow_of(f) else { return out };
                let id = self.values[flow].get_str("id").unwrap_or_default();
                for ui in self.uis.get(id).into_iter().flatten() {
                    if has(&self.values[ui], &["nodes", name]) {
                        out.push(self.line(ui, &["nodes", name]));
                    }
                }
            }
            Kind::CatalogKey => {
                // the catalog a screen names, and the other locales beside it; a catalog's own key, its folder's
                let folder = match self.value(f).and_then(|v| v.get_str("catalog")) {
                    Some(c) => nodepath::dirname(&nodepath::join2(&nodepath::dirname(f), c)),
                    None => nodepath::dirname(f),
                };
                let mut locales: Vec<&String> =
                    self.values.keys().filter(|p| nodepath::dirname(p) == folder && p.ends_with(".json")).collect();
                locales.sort();
                for c in locales {
                    if has(&self.values[c], &[name]) {
                        out.push(self.line(c, &[name]));
                    }
                }
            }
            Kind::Action if self.binding_effect(f, name) => {
                let flow = self.flow_of(f).and_then(|flow| self.values.get(flow));
                match flow {
                    Some(v) if has(v, &["effects", name]) => {
                        out.push(self.line(self.flow_of(f).unwrap(), &["effects", name]))
                    }
                    _ => out = self.actions(f, name),
                }
            }
            Kind::Action | Kind::Entity => {
                let section = if s.kind == Kind::Action { "actions" } else { "entities" };
                for d in self.domain_of(f).into_iter().flatten() {
                    if has(&self.values[d], &[section, name]) {
                        out.push(self.line(d, &[section, name]));
                    }
                }
            }
            Kind::Invariant => {
                for d in self.domain_of(f).into_iter().flatten() {
                    let list = self.values[d].get_array("invariants").into_iter().flatten();
                    for (i, inv) in list.enumerate() {
                        if inv.get_str("id") == Some(name) {
                            out.push(self.line(d, &["invariants", &i.to_string(), "id"]));
                        }
                    }
                }
            }
            Kind::Page | Kind::Frame => {
                let section = if s.kind == Kind::Page { "pages" } else { "frames" };
                for nav in self.nav_of(f) {
                    if self.value(&nav).is_some_and(|v| has(v, &[section, name])) {
                        out.push(self.line(&nav, &[section, name]));
                    }
                }
            }
            Kind::Nav => {
                for nav in self.navs.get(name).into_iter().flatten() {
                    out.push(self.line(nav, &["id"]));
                }
            }
            Kind::Flow => {
                if let Some(flow) = self.flows.get(name) {
                    out.push(self.line(flow, &["id"]));
                }
            }
            Kind::Domain => {
                for d in self.domains.get(name).into_iter().flatten() {
                    out.push(self.line(d, &["id"]));
                }
            }
        }
        out
    }

    /// where the domain a file's flow names gives an action
    fn actions(&self, f: &str, name: &str) -> Vec<(String, usize)> {
        let has = |v: &Value| v.get_object("actions").is_some_and(|a| a.get(name).is_some());
        self.domain_of(f)
            .into_iter()
            .flatten()
            .filter(|d| has(&self.values[*d]))
            .map(|d| self.line(d, &["actions", name]))
            .collect()
    }
}

/// the line of a byte in a text, from 1
fn line_of(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

/// every place of a workspace's graphs, its definition held to the files' own: how many places, and every one that
/// goes elsewhere than the files say (or nowhere when they give one), and the names given nowhere
struct Held {
    places: usize,
    went: usize,
    wrong: Vec<String>,
    nowhere: BTreeMap<String, usize>,
}

fn held(root: &str) -> Held {
    let snap = Workspace::on_disk(root).snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    let files = index::files(&snap);
    yaml::parsing_once(|| {
        let graphs = Graphs::read(&snap, &files);
        let mut out = Held { places: 0, went: 0, wrong: Vec::new(), nowhere: BTreeMap::new() };
        for (path, s) in index.all() {
            out.places += 1;
            let text = &graphs.texts[path];
            let mid = s.bytes.start + s.bytes.len() / 2;
            let mut found: Vec<(String, usize)> = definition(&index, path, mid)
                .into_iter()
                .map(|l| {
                    let t = &graphs.texts[&l.path];
                    assert_eq!(&t[l.bytes.clone()], &*s.name, "{path}: {s:?} goes to {l:?}");
                    let line = line_of(t, l.bytes.start);
                    (l.path, line)
                })
                .collect();
            let mut expected = graphs.given(path, s);
            found.sort();
            expected.sort();
            if found != expected {
                let line = line_of(text, s.bytes.start);
                out.wrong.push(format!(
                    "{path}:{line} {} {} ({:?}): went to {found:?}, the files give {expected:?}",
                    s.kind.as_str(),
                    s.name,
                    s.role
                ));
            }
            if found.is_empty() && s.role == Role::Words {
                // plain words, where the nav's catalog gives no such key
            } else if found.is_empty() {
                let rel = path.strip_prefix(root).unwrap_or(path).trim_start_matches('/');
                *out.nowhere.entry(format!("{} {} ({rel})", s.kind.as_str(), s.name)).or_default() += 1;
            } else if s.role != Role::Definition {
                out.went += 1;
            }
        }
        out
    })
}

#[test]
fn every_place_of_the_examples_goes_where_their_files_give_its_name() {
    let root = normalize(&format!("{}/../../examples", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string();
    let h = held(&root);
    assert_eq!(h.wrong, Vec::<String>::new());
    assert_eq!(h.nowhere.keys().collect::<Vec<_>>(), ["flow qauth.login (qauth-authorize/flow.yaml)"]);
    assert!(h.went > 500, "{} of {} places went to a definition", h.went, h.places);
}

/// by hand, K5 on delurio's graphs: `DELURIO_K5_ROOT=~/delurio/graphs cargo test --release -p delurio-lang --test
/// definitions -- --ignored --nocapture`
#[test]
#[ignore]
fn every_place_of_delurio_graphs_goes_where_their_files_give_its_name() {
    let Ok(root) = std::env::var("DELURIO_K5_ROOT") else { return };
    let root = normalize(&root).trim_end_matches('/').to_string();
    let started = std::time::Instant::now();
    let h = held(&root);
    eprintln!(
        "{} places, {} named elsewhere went to their definition, {} wrong, in {:?}",
        h.places,
        h.went,
        h.wrong.len(),
        started.elapsed()
    );
    eprintln!("given nowhere, by the index and by the files alike:");
    for (n, times) in &h.nowhere {
        eprintln!("  {n} ×{times}");
    }
    for w in &h.wrong {
        eprintln!("WRONG {w}");
    }
    assert!(h.wrong.is_empty(), "{} wrong", h.wrong.len());
}
