//! The code that changed without the graph that names it (SPEC.md §15, What a change must answer): each graph and each
//! domain with a `source:` anchor the change touches, as `affected` reads one, and none of whose own files changed.

use super::{
    Anchor, Change, anchor_hit, basename, dirname, generated, inside, is_doc, load_model, may_be_domain_name, preload,
    trim_graphs,
};
use crate::nodepath::normalize;
use crate::yaml::parsing_once;

/// an anchor of a graph on code the change touches
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TouchedAnchor {
    /// the graph file, repository-relative
    pub file: String,
    /// the keys from the file's top to its `source`
    pub path: Vec<String>,
    /// how the change touches it, and whose anchor it is
    pub say: String,
}

/// a graph whose code changed and whose own files did not
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unanswered {
    pub id: String,
    /// `flow`, `navigation graph` or `domain`
    pub what: &'static str,
    /// its anchors on the changed code, in its files' order; at least one
    pub anchors: Vec<TouchedAnchor>,
}

/// the graphs of the change's graphs folder that it leaves unanswered. `app` is where the anchors' paths start from,
/// repository-relative ("" for its root). Err, in words, when the change or a graph cannot be read: what is unanswered
/// is then not known.
pub fn unanswered(change: &Change<'_>, app: &str) -> Result<Vec<Unanswered>, String> {
    parsing_once(|| find(change, app))
}

fn find(change: &Change<'_>, app: &str) -> Result<Vec<Unanswered>, String> {
    let files = match &change.files {
        Some(files) if change.complete => files,
        _ => return Err(change.why.clone().unwrap_or_else(|| "the change cannot be read".to_string())),
    };
    let graphs_dir = trim_graphs(&change.graphs);
    preload(change.head, &graphs_dir);
    let model = load_model(change.head, &graphs_dir);
    if let Some((file, why)) = model.broken.first() {
        return Err(format!("{file} does not load ({why})"));
    }
    // the changed files of the graphs folder that someone writes: not what a tool writes, nor words for people
    let written: Vec<&str> = files
        .iter()
        .flat_map(|f| std::iter::once(f.path.as_str()).chain(f.from.as_deref()))
        .filter(|p| inside(&graphs_dir, p) && !generated(&graphs_dir, p) && !is_doc(p))
        .collect();
    let on_changed = |anchors: &[Anchor]| -> Vec<TouchedAnchor> {
        let mut out = Vec::new();
        for a in anchors {
            let from_app = if app.is_empty() { a.path.clone() } else { normalize(&format!("{app}/{}", a.path)) };
            let a = Anchor { path: from_app, ..a.clone() };
            if let Some((_, how)) = files.iter().find_map(|f| anchor_hit(f, &a)) {
                let say = format!("{how}: the anchor of {} in {}", a.at, basename(&a.file));
                out.push(TouchedAnchor { file: a.file, path: a.segs, say });
            }
        }
        out
    };
    let mut out = Vec::new();
    for g in &model.graphs {
        // a file is the innermost graph's it lies in
        let own = |p: &&str| {
            inside(&g.dir, p) && !model.graphs.iter().any(|x| x.dir.len() > g.dir.len() && inside(&x.dir, p))
        };
        if !written.iter().any(own) {
            let what = if g.kind == super::GraphKind::Flow { "flow" } else { "navigation graph" };
            out.push(Unanswered { id: g.id.clone(), what, anchors: on_changed(&g.anchors) });
        }
    }
    for d in &model.domains {
        let own =
            |p: &&str| d.files.iter().any(|f| f == p) || (dirname(p) == d.dir && may_be_domain_name(&basename(p)));
        if !written.iter().any(own) {
            out.push(Unanswered { id: d.id.clone(), what: "domain", anchors: on_changed(&d.anchors) });
        }
    }
    out.retain(|u| !u.anchors.is_empty());
    Ok(out)
}
