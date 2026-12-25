//! The check in parts, as an editor runs it while a folder is edited: one part at a time, each reading the editor's
//! unsaved buffers over the folder (`sources`).
//!
//! - A **unit** is a graph folder inside no other one (it holds a flow.yaml or a nav.yaml, and the graphs nested in
//!   it). Its check, `check_unit`, is `delurio check <unit>` itself: the unit's graphs, its files' schema, its needs
//!   held to their evidence, its kit's own findings, read through the whole folder's sources. No narrower entry is
//!   written: a flow's own rules alone (`check_flow_folder`) miss its files' schema findings and all of its needs', and
//!   cost the same walk.
//! - The **shared** files are those of no unit: the domain, the gaps, a kit or a catalog that no graph's folder holds.
//!   `check_shared` checks the folder with every unit's files hidden but its needs.yaml, and each flow beside one
//!   written as its id alone, and keeps the findings on shared files: the domain's own rules read the domain's files
//!   alone, and the gaps' rules read of each flow its id and of each need its state, which its needs.yaml says. The
//!   claims' rules read of each flow its id, its `claims` and the actions it invokes, which its text here keeps.
//!
//! Each unit's findings are the whole check's on the unit's files, and the units' and the shared files' findings put
//! together (`merge`) are the whole check's (tests/units.rs). A layout this does not cover is checked whole
//! (`Partition::Whole`): a graph at the folder's root, or a domain, gaps or claims file inside a unit, whose rules read it with
//! every other domain or needs file.

use std::collections::HashMap;
use std::sync::Arc;

use indexmap::IndexMap;

use crate::check::{CheckResult, Report, SKIP, check_part, graph_dirs, graph_files, in_check_order};
use crate::claims::invoked;
use crate::js;
use crate::nodepath::{basename, dirname, join2, resolve1};
use crate::schemas::{SchemaKind, schema_kind_of};
use crate::sources::{self, Kind, Overlay, Sources};
use crate::yaml::read_yaml;

const NEEDS_FILE: &str = "needs.yaml";
const GAPS_FILE: &str = "needs.gaps.yaml";
const FLOW_FILE: &str = "flow.yaml";

/// how a folder's check is split
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Partition {
    /// each unit checked alone, and the files of none checked together
    Units {
        /// the folder, absolute
        root: String,
        /// the units' folders, absolute, in path order
        units: Vec<String>,
    },
    /// a layout the units do not cover: the folder is checked whole
    Whole(WhyWhole),
}

/// why a folder is checked whole
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WhyWhole {
    /// no graph is in it
    NoGraph,
    /// the folder is a graph's own: it is its one unit
    GraphAtRoot,
    /// a domain file lies in a unit (the file): the domain's rules read it with every other domain file
    DomainInUnit(String),
    /// a gaps file lies in a unit (the file): its rules read the needs of every flow under its folder
    GapsInUnit(String),
    /// a claims file lies in a unit (the file): its rules read every flow under its folder
    ClaimsInUnit(String),
}

/// `path` is `dir` or lies inside it (both absolute)
fn is_in(path: &str, dir: &str) -> bool {
    path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
}

/// how the folder `root` is checked in parts, read through `sources`
pub fn partition(root: &str, sources: &Arc<dyn Sources>) -> Partition {
    sources::reading(sources.clone(), || {
        let root = resolve1(root);
        let mut units: Vec<String> = Vec::new();
        // in path order, a folder before the ones inside it: the first of a nesting is its unit
        for dir in graph_dirs(&root) {
            if dir == root {
                return Partition::Whole(WhyWhole::GraphAtRoot);
            }
            if !units.iter().any(|u| is_in(&dir, u)) {
                units.push(dir);
            }
        }
        if units.is_empty() {
            return Partition::Whole(WhyWhole::NoGraph);
        }
        for unit in &units {
            let mut files = Vec::new();
            graph_files(unit, &mut files);
            for file in files {
                if basename(&file) == GAPS_FILE {
                    return Partition::Whole(WhyWhole::GapsInUnit(file));
                }
                match schema_kind_of(&file) {
                    Some(SchemaKind::Domain) => return Partition::Whole(WhyWhole::DomainInUnit(file)),
                    Some(SchemaKind::Claims) => return Partition::Whole(WhyWhole::ClaimsInUnit(file)),
                    _ => {}
                }
            }
        }
        Partition::Units { root, units }
    })
}

/// the unit a file belongs to (an absolute path, or one relative to the working directory, as a finding's file is);
/// None for a shared file
pub fn unit_of<'u>(file: &str, units: &'u [String]) -> Option<&'u str> {
    let file = resolve1(file);
    units.iter().find(|u| is_in(&file, u)).map(String::as_str)
}

/// one unit's check, as `delurio check <unit>` gives it (`--no-app` when `app` is None, else `--app <app>`), reading
/// `sources`: the findings on the unit's files are the whole check's on them, and those it gives on another's files
/// (a kit's own, where the kit lies elsewhere) the whole check gives too
pub fn check_unit(unit: &str, app: Option<&str>, sources: &Arc<dyn Sources>) -> Report {
    sources::reading(sources.clone(), || check_part(&[unit.to_string()], app))
}

/// the check of the files of no unit: `delurio check <root>` on the folder with every unit's files hidden but its
/// needs.yaml, each flow beside a needs.yaml, and every flow where the folder has claims, written as its id and what the
/// claims read of it alone (as it is, with its ui.yaml, where it cannot be read), keeping only the findings on shared files; the counts of the report are this run's
pub fn check_shared(root: &str, units: &[String], app: Option<&str>, sources: &Arc<dyn Sources>) -> Report {
    let root = resolve1(root);
    let hidden = sources::reading(sources.clone(), || {
        let mut over = Overlay::new(sources.clone());
        // the claims read every flow, and not only those with needs
        let mut all = Vec::new();
        graph_files(&root, &mut all);
        let claims = all.iter().any(|f| schema_kind_of(f) == Some(SchemaKind::Claims));
        for unit in units {
            let mut files = Vec::new();
            every_file(unit, &mut files);
            let kept: Vec<&String> = files.iter().filter(|f| basename(f) == NEEDS_FILE).collect();
            // each flow beside a needs.yaml, as its id or as it is
            let mut stubs: HashMap<String, Option<String>> = HashMap::new();
            for needs in &kept {
                let dir = dirname(needs);
                let flow = join2(&dir, FLOW_FILE);
                if sources::is_file(&flow) {
                    let stub = sources::read_text(&flow).ok().and_then(|text| stub_of(&text));
                    stubs.insert(flow, stub);
                }
            }
            if claims {
                for flow in files.iter().filter(|f| basename(f) == FLOW_FILE) {
                    let stub = sources::read_text(flow).ok().and_then(|text| stub_of(&text));
                    stubs.insert(flow.clone(), stub);
                }
            }
            for file in &files {
                if basename(file) == NEEDS_FILE {
                    continue;
                }
                match stubs.get(file.as_str()) {
                    Some(Some(stub)) => over.put(file, stub.as_str()),
                    Some(None) => {}
                    None => {
                        let beside = join2(&dirname(file), FLOW_FILE);
                        let kept_beside = basename(file) == "ui.yaml" && matches!(stubs.get(&beside), Some(None));
                        if !kept_beside {
                            over.delete(file);
                        }
                    }
                }
            }
        }
        Arc::new(over) as Arc<dyn Sources>
    });
    let mut report = sources::reading(hidden, || check_part(std::slice::from_ref(&root), app));
    report.results.retain(|r| unit_of(&r.file, units).is_none());
    report
}

/// every file under `dir`, but in the folders the check does not look into
fn every_file(dir: &str, out: &mut Vec<String>) {
    let mut names = sources::names(dir).unwrap_or_default();
    names.sort();
    for name in names {
        if SKIP.contains(&name.as_str()) || name.starts_with('.') {
            continue;
        }
        let path = join2(dir, &name);
        match sources::kind(&path) {
            Some(Kind::Folder) if sources::is_walked(&path) => every_file(&path, out),
            Some(Kind::Folder) => {}
            Some(_) => out.push(path),
            None => {}
        }
    }
}

/// a flow as the gaps' and the claims' rules read it: its id, and where it has them its domain, its `claims` and the
/// actions it invokes, in a flow of one final state; None when its text is not read as YAML here
fn stub_of(text: &str) -> Option<String> {
    let doc = read_yaml(text).ok()?;
    let id = match doc.get("id").and_then(js::Value::as_str) {
        Some(id) => format!("id: {}\n", js::quote_string(id)),
        None => String::new(),
    };
    let mut read = String::new();
    for key in ["domain", "claims"] {
        if let Some(value) = doc.get(key) {
            read.push_str(&format!("{key}: {}\n", js::stringify(value))); // JSON is YAML
        }
    }
    let mut steps = String::new();
    for (i, action) in doc.as_object().map(invoked).unwrap_or_default().iter().enumerate() {
        steps.push_str(&format!("  i{i}: {{ invoke: {{ action: {} }} }}\n", js::quote_string(action)));
    }
    Some(format!("schema: delurio-graph/0\nkind: flow\n{id}{read}initial: s\nstates:\n  s: {{ type: final }}\n{steps}"))
}

/// the findings of several parts as one check's: a finding several parts give is given once, as often as the one part
/// that gives it most often (a kit's own findings come with each unit that draws with it, and the whole check gives
/// them once); in the order `delurio check` gives them
pub fn merge(parts: &[&[CheckResult]]) -> Vec<CheckResult> {
    let mut most: IndexMap<&CheckResult, usize> = IndexMap::new();
    for part in parts {
        let mut counts: HashMap<&CheckResult, usize> = HashMap::new();
        for r in *part {
            let n = counts.entry(r).or_default();
            *n += 1;
            let seen = most.entry(r).or_default();
            *seen = (*seen).max(*n);
        }
    }
    let mut out: Vec<CheckResult> = most.into_iter().flat_map(|(r, n)| std::iter::repeat_n(r.clone(), n)).collect();
    in_check_order(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stub_carries_the_id_alone() {
        let flow = "schema: delurio-graph/0\nkind: flow\nid: notes.edit\ntitle: Düzenle 日本語\ninitial: a\nstates:\n  a: {}\n";
        assert_eq!(
            stub_of(flow).as_deref(),
            Some(
                "schema: delurio-graph/0\nkind: flow\nid: \"notes.edit\"\ninitial: s\nstates:\n  s: { type: final }\n"
            )
        );
        // with what the claims read of it: its domain, its list and the actions it invokes
        let claimed = "kind: flow\nid: x\ndomain: shop\nclaims: { api: [POST /a] }\nstates:\n  a: { title: A, invoke: { action: go } }\n";
        let back = read_yaml(&stub_of(claimed).unwrap()).unwrap();
        assert_eq!(back.get("domain").and_then(js::Value::as_str), Some("shop"));
        assert_eq!(back.get("claims").map(js::stringify).as_deref(), Some(r#"{"api":["POST /a"]}"#));
        assert_eq!(invoked(back.as_object().unwrap()), ["go"]);
        // an id that is no text is none, and a text that is not YAML is no stub
        assert!(stub_of("kind: flow\nid: 3\n").is_some_and(|s| !s.contains("id:")));
        assert_eq!(stub_of("id: [\n"), None);
        // the id read back is the id written, quotes and all
        let odd = "kind: flow\nid: 'a \"b\" ğ\\\\'\n";
        let stub = stub_of(odd).unwrap();
        let back = read_yaml(&stub).unwrap();
        assert_eq!(back.get("id").and_then(js::Value::as_str), Some("a \"b\" ğ\\\\"));
    }

    #[test]
    fn inside_a_folder_is_by_whole_names() {
        assert!(is_in("/g/notes/edit/flow.yaml", "/g/notes"));
        assert!(is_in("/g/notes", "/g/notes"));
        assert!(!is_in("/g/notes-old/flow.yaml", "/g/notes"));
        let units = ["/g/a".to_string(), "/g/b".to_string()];
        assert_eq!(unit_of("/g/b/ui.yaml", &units), Some("/g/b"));
        assert_eq!(unit_of("/g/domain/domain.yaml", &units), None);
    }
}
