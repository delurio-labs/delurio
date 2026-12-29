//! The parts a folder's check runs in while it is edited, and what each part reads: the panel's `unitPlanOf`
//! (`libs/server/src/graphs/engine/units.ts`) on the core's units (`delurio_core::units`). A file's part says which
//! check gives its findings (T1); a part's reads say which edits make that check stale (and kill a child running it),
//! which of the editor's buffers its child is given (`request`), and what its result is kept by (the cache).
//!
//! A part's reads are rules over paths rather than a list, so a file made after them is judged as well:
//!
//! - a **unit** reads its own files, the files of no unit (the domain, the gaps, a kit or a catalog no graph's folder
//!   holds), and the files of each unit its ui.yaml files take a catalog or a kit from; a unit with a `starts:` reads
//!   every flow.yaml under the folder too, for the id and context of the flow it starts (starts.rs `flows_under`); a
//!   navigation graph, or a ui.yaml that does not read here, reads every file;
//! - the **shared** files' check reads those, and of each unit its needs.yaml, the flow.yaml beside it and that
//!   flow's ui.yaml (`units::check_shared` writes each flow as its id alone);
//! - a folder checked **whole** reads every file.
//!
//! Whatever lies outside the folder (the project's file, the application's code, a catalog or kit named outside it) is
//! read by every part.

use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;

use delurio_core::nodepath::{basename, dirname, is_absolute, join2, normalize, resolve1};
use delurio_core::sources::{self, Kind, Sources};
use delurio_core::units::{Partition, WhyWhole, partition, unit_of};
use delurio_core::yaml::read_yaml;

/// the folders the check does not look into (check.rs `SKIP`), and any whose name starts with a dot
const SKIP: [&str; 5] = ["viz", "video", "recording", "node_modules", ".git"];

/// which check gives a file's findings while it is edited
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    /// the check of a unit (its folder, absolute): `delurio check <unit>`
    Unit(String),
    /// the check of the files of no unit (`units::check_shared`)
    Shared,
    /// the folder is checked whole (`Partition::Whole`): a file's check is the folder's
    Whole,
}

/// a folder of graphs, split as its check is
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// the folder, absolute
    pub root: String,
    /// its units' folders, absolute, in path order; none when it is checked whole
    pub units: Arc<[String]>,
    /// why it is checked whole; None when it is checked in units
    pub whole: Option<WhyWhole>,
}

impl Plan {
    /// how the folder `root` is checked while it is edited, read through `sources` (the disk with the editor's buffers)
    pub fn of(root: &str, sources: &Arc<dyn Sources>) -> Plan {
        match partition(root, sources) {
            Partition::Units { root, units } => Plan { root, units: units.into(), whole: None },
            Partition::Whole(why) => Plan { root: resolve1(root), units: Arc::from([]), whole: Some(why) },
        }
    }

    /// the part whose check gives the findings of `file` (absolute, or relative to the working directory); None for a
    /// file outside the folder
    pub fn part_of(&self, file: &str) -> Option<Part> {
        let file = resolve1(file);
        if !is_in(&file, &self.root) {
            return None;
        }
        if self.whole.is_some() {
            return Some(Part::Whole);
        }
        Some(match unit_of(&file, &self.units) {
            Some(unit) => Part::Unit(unit.to_string()),
            None => Part::Shared,
        })
    }

    /// what the check of `part` reads, its ui.yaml and flow.yaml files read through `sources`
    pub fn reads(&self, part: &Part, sources: &Arc<dyn Sources>) -> Reads {
        let what = match part {
            Part::Whole => What::Everything,
            Part::Shared => What::Shared,
            Part::Unit(unit) => sources::reading(sources.clone(), || self.unit_reads(&resolve1(unit))),
        };
        Reads { root: self.root.clone(), units: self.units.clone(), what }
    }

    fn unit_reads(&self, unit: &str) -> What {
        let mut files = Vec::new();
        files_under(unit, &mut files);
        let mut units = BTreeSet::from([unit.to_string()]);
        let mut starts = false;
        for file in &files {
            match basename(file).as_str() {
                "nav.yaml" => return What::Everything,
                "flow.yaml" if !starts => {
                    starts = sources::read_text(file).is_ok_and(|text| says_starts(&text));
                }
                "ui.yaml" => {
                    let Ok(text) = sources::read_text(file) else { continue };
                    // the CLI may read what this does not: every file, then
                    let Ok(doc) = read_yaml(&text) else { return What::Everything };
                    for (field, is_kit) in [("catalog", false), ("kit", true)] {
                        let named = doc.get_str(field).and_then(|value| named_folder(file, value, is_kit));
                        if let Some(owner) = named.and_then(|at| unit_of(&join2(&at, "x"), &self.units)) {
                            units.insert(owner.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        What::Unit { units, starts }
    }
}

/// what a part's check reads (the module's rules)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reads {
    root: String,
    units: Arc<[String]>,
    what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    /// every file
    Everything,
    /// a unit's check: the files of these units, of no unit, and with `starts` every flow.yaml
    Unit { units: BTreeSet<String>, starts: bool },
    /// the shared files' check
    Shared,
}

impl Reads {
    /// the folder, absolute
    pub fn root(&self) -> &str {
        &self.root
    }

    /// whether the check reads every file under the folder
    pub fn everything(&self) -> bool {
        self.what == What::Everything
    }

    /// the units whose files the check reads, its own first; empty when it reads every file or is the shared check
    pub fn units(&self) -> Vec<&str> {
        match &self.what {
            What::Unit { units, .. } => units.iter().map(String::as_str).collect(),
            _ => Vec::new(),
        }
    }

    /// whether the check reads every flow.yaml under the folder for a flow's id and context (a unit with `starts:`)
    pub fn starts(&self) -> bool {
        matches!(self.what, What::Unit { starts: true, .. })
    }

    /// whether the check may read the file at `path` (absolute, or relative to the working directory): an edit there
    /// makes its last result stale, and a buffer there is given to its child
    pub fn holds(&self, path: &str) -> bool {
        let path = resolve1(path);
        if !is_in(&path, &self.root) {
            return true;
        }
        let owner = unit_of(&path, &self.units);
        match &self.what {
            What::Everything => true,
            What::Unit { units, starts } => match owner {
                None => true,
                Some(unit) => units.contains(unit) || (*starts && basename(&path) == "flow.yaml"),
            },
            What::Shared => {
                owner.is_none() || matches!(basename(&path).as_str(), "needs.yaml" | "flow.yaml" | "ui.yaml")
            }
        }
    }
}

/// the folder as a part's check sees it when it is given its reads alone: under the folder, a file its reads do not
/// hold is not there. A part's check reads only what its reads hold, so its findings through these sources are its
/// findings through `under` (tests/plan.rs holds it, as S1 measured it on the panel's units).
pub struct Only {
    under: Arc<dyn Sources>,
    reads: Reads,
}

impl Only {
    pub fn new(under: Arc<dyn Sources>, reads: Reads) -> Only {
        Only { under, reads }
    }
}

impl Sources for Only {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        if self.reads.holds(path) {
            self.under.read(path)
        } else {
            // ENOENT: what the disk gives for a file that is not there
            Err(io::Error::from_raw_os_error(2))
        }
    }

    fn kind(&self, path: &str) -> Option<Kind> {
        match self.under.kind(path)? {
            Kind::Folder => Some(Kind::Folder),
            kind => self.reads.holds(path).then_some(kind),
        }
    }

    fn names(&self, dir: &str) -> io::Result<Vec<String>> {
        let names = self.under.names(dir)?;
        Ok(names.into_iter().filter(|name| self.kind(&join2(dir, name)).is_some()).collect())
    }

    fn is_link(&self, path: &str) -> bool {
        self.under.is_link(path)
    }
}

/// `path` is `dir` or lies inside it (both absolute and normal)
pub(crate) fn is_in(path: &str, dir: &str) -> bool {
    path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
}

/// every file under `dir`, read through the thread's sources, but in the folders the check does not look into
pub(crate) fn files_under(dir: &str, out: &mut Vec<String>) {
    let mut names = sources::names(dir).unwrap_or_default();
    names.sort();
    for name in names {
        if SKIP.contains(&name.as_str()) || name.starts_with('.') {
            continue;
        }
        let path = join2(dir, &name);
        match sources::kind(&path) {
            Some(Kind::Folder) if sources::is_walked(&path) => files_under(&path, out),
            Some(Kind::Folder) => {}
            Some(_) => out.push(path),
            None => {}
        }
    }
}

/// the folder a ui.yaml's `catalog` or `kit` names (absolute): a catalog's is the folder that holds it, as its locales
/// lie beside it; a kit is a folder, or the folder of the kit.yaml named
fn named_folder(ui: &str, value: &str, is_kit: bool) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    let joined = if is_absolute(value) { normalize(value) } else { normalize(&join2(&dirname(ui), value)) };
    let joined = match joined.strip_suffix('/') {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => joined,
    };
    let lower = joined.to_ascii_lowercase();
    let is_file = lower.ends_with(".yaml") || lower.ends_with(".yml");
    Some(if is_kit && !is_file { joined } else { dirname(&joined) })
}

/// whether a flow's text says `starts` as a word (the panel's `/\bstarts\b/`): it may start another flow
fn says_starts(text: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    text.match_indices("starts")
        .any(|(at, w)| !word(text[..at].chars().next_back()) && !word(text[at + w.len()..].chars().next()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_is_a_whole_word() {
        assert!(says_starts("states:\n  a:\n    starts: { flow: x }\n"));
        assert!(says_starts("starts"));
        assert!(!says_starts("restarts: 3\nstarts_at: 1\n"));
        assert!(says_starts("ğ starts ş"));
    }

    #[test]
    fn a_catalog_is_its_folder_and_a_kit_its_own() {
        let ui = "/g/düzenle/ui.yaml";
        assert_eq!(named_folder(ui, "catalog/en.json", false).as_deref(), Some("/g/düzenle/catalog"));
        assert_eq!(named_folder(ui, "../kit", true).as_deref(), Some("/g/kit"));
        assert_eq!(named_folder(ui, "../kit/", true).as_deref(), Some("/g/kit"));
        assert_eq!(named_folder(ui, "../日本語/kit.YAML", true).as_deref(), Some("/g/日本語"));
        assert_eq!(named_folder(ui, "/k/kit.yml", true).as_deref(), Some("/k"));
        assert_eq!(named_folder(ui, "", false), None);
    }

    #[test]
    fn inside_a_folder_is_by_whole_names() {
        assert!(is_in("/g/a/b", "/g/a"));
        assert!(is_in("/g/a", "/g/a"));
        assert!(!is_in("/g/ab", "/g/a"));
    }
}
