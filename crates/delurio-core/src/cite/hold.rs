//! What `check` holds of citations (SPEC.md §16): that what one names in the project's graphs is there, and is one
//! thing. In a graph's own words they are read always, as warnings; in code where `check.citations` of the project's
//! file asks, as errors. A graph that cannot be read is the load's own finding, so a citation into one is passed over.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::graphs::{Graphs, Miss};
use super::{Cited, Mention, mentions};
use crate::anchors::words;
use crate::check::{SKIP, count, graph_files};
use crate::config::{self, Config};
use crate::domain::pointer;
use crate::error::At;
use crate::js;
use crate::nodepath::{basename, dirname, join2, relative, resolve1};
use crate::schemas::schema_kind_of;
use crate::sources;
use crate::starts::root_of;
use crate::yaml::{key_at, read_yaml};

/// a file larger than this is not read
const LARGEST: u64 = 2 * 1024 * 1024;

/// a citation that names nothing, two things or a line
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiteProblem {
    pub rule: &'static str,
    /// in code, where it is an error; in a graph's words it is a warning
    pub in_code: bool,
    /// absolute
    pub file: String,
    pub at: At,
    pub message: String,
    /// the graph whose words cite, or the file of the code from the application's root
    pub graph: String,
    pub element: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Held {
    pub problems: Vec<CiteProblem>,
    /// what is said once, rather than as a finding each
    pub said: Vec<String>,
    /// whether the project asks for its code's citations, and --no-app keeps them from being looked for
    pub not_looked_for: bool,
}

/// a citation held once, however often it is written: the rule it breaks and why, if any
struct Holder {
    graphs: Graphs,
    known: HashMap<Cited, Option<(&'static str, String)>>,
}

impl Holder {
    fn new(folders: &[String]) -> Holder {
        Holder { graphs: Graphs::under(folders, false), known: HashMap::new() }
    }

    fn broken(&mut self, m: &Mention<'_>) -> Option<(&'static str, String)> {
        let Some(cited) = &m.cited else {
            let why = format!("{} cites a line, which the next change moves: cite the part by its name", m.text);
            return Some(("citation-line", why));
        };
        if let Some(known) = self.known.get(cited) {
            return known.clone();
        }
        let found = match self.graphs.find_in_text(cited) {
            Ok(_) | Err(Miss::Unreadable(_)) => None,
            Err(miss) => {
                let rule = if matches!(miss, Miss::Unknown { .. }) { "citation-unknown" } else { "citation-ambiguous" };
                Some((rule, format!("{} {}", cited.text(), miss.said())))
            }
        };
        self.known.insert(cited.clone(), found.clone());
        found
    }
}

/// `path` is `dir` or lies in it (both absolute and normal)
fn is_in(path: &str, dir: &str) -> bool {
    path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/') || dir.ends_with('/'))
}

/// Every citation the check of `roots` holds: those in the words of its graph files, and those in the code the
/// project's file lists, with `app` the application's folder (None for --no-app).
pub fn check_citations(roots: &[String], files: &[String], app: Option<&str>) -> Held {
    let mut out = Held::default();
    let project = roots.first().and_then(|r| config::find(r)).and_then(|f| config::read(&f).ok());
    // the project's graphs, and those given that lie outside them; with no project's file, the folder called `graphs`
    // that holds the ones given, as a flow's `starts` looks for the flow it starts
    let own = project.as_ref().map(Config::graph_folders).unwrap_or_default();
    let mut folders = own.clone();
    for root in roots {
        let root = if own.is_empty() && !is_called_graphs(root) { root_or_itself(root) } else { root.clone() };
        if !folders.iter().any(|f| is_in(&root, f)) {
            folders.push(root);
        }
    }
    let mut holder = Holder::new(&folders);
    in_words(files, &mut holder, &mut out);

    let Some(project) = project.filter(|p| p.citations.is_some()) else { return out };
    let Some(app) = app else {
        out.not_looked_for = true;
        return out;
    };
    if folders != own {
        holder = Holder::new(&own);
    }
    in_code(&project, app, &mut holder, &mut out);
    out
}

fn is_called_graphs(dir: &str) -> bool {
    basename(dir) == "graphs"
}

/// the nearest folder called `graphs` above the folder given, or itself where none is
fn root_or_itself(dir: &str) -> String {
    let root = root_of(dir);
    if is_called_graphs(&root) { root } else { dir.to_string() }
}

fn in_words(files: &[String], holder: &mut Holder, out: &mut Held) {
    for file in files {
        let Some(kind) = schema_kind_of(file) else { continue };
        // the schema rule, or the graph's load, says why a file cannot be read
        let Ok(text) = sources::read_text(file) else { continue };
        let Ok(doc) = read_yaml(&text) else { continue };
        let graph = doc.get_str("id").map_or_else(|| basename(&dirname(file)), str::to_string);
        for (path, said) in words(kind, &doc) {
            for m in mentions(said) {
                let Some((rule, why)) = holder.broken(&m) else { continue };
                out.problems.push(CiteProblem {
                    rule,
                    in_code: false,
                    file: file.clone(),
                    at: key_at(&text, &path),
                    message: format!("{}: {why} (SPEC.md §16)", path.join(".")),
                    graph: graph.clone(),
                    element: format!("{}#{}/{}", basename(file), pointer(&path), m.text),
                });
            }
        }
    }
}

/// where a byte of a text is, its column in UTF-16 units as every finding's
fn place(text: &str, at: usize) -> At {
    let before = &text[..at];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    At { line: before.matches('\n').count() + 1, column: js::len16(&before[line_start..]) + 1 }
}

fn in_code(project: &Config, app: &str, holder: &mut Holder, out: &mut Held) {
    let (files, missing) = code_files(project);
    let text = sources::read_text(&project.file).unwrap_or_default();
    for (i, entry) in missing {
        let path = ["check".to_string(), "citations".to_string(), i.to_string()];
        out.problems.push(CiteProblem {
            rule: "config",
            in_code: false,
            file: project.file.clone(),
            at: key_at(&text, &path),
            message: format!("check.citations: {entry} is not there"),
            graph: String::new(),
            element: format!("{}#{}", config::FILE, pointer(&path)),
        });
    }
    let mut left_out = 0;
    for file in files {
        let small = std::fs::metadata(&file).is_ok_and(|m| m.len() <= LARGEST);
        let text = if small { std::fs::read(&file).ok().and_then(|b| String::from_utf8(b).ok()) } else { None };
        let Some(text) = text else {
            left_out += 1;
            continue;
        };
        for m in mentions(&text) {
            let Some((rule, why)) = holder.broken(&m) else { continue };
            out.problems.push(CiteProblem {
                rule,
                in_code: true,
                file: file.clone(),
                at: place(&text, m.at),
                message: format!("{why} (SPEC.md §16)"),
                graph: relative(app, &file),
                element: m.text.split_whitespace().collect::<Vec<_>>().join(" "),
            });
        }
    }
    if left_out > 0 {
        out.said.push(format!(
            "check.citations: {} not UTF-8 or over 2 MiB, and not read for citations (SPEC.md §16)",
            if left_out == 1 { "1 file is".to_string() } else { format!("{} are", count(left_out, "file")) }
        ));
    }
}

/// the files `check.citations` lists, absolute and in order, without the graph files, whose words are read as a
/// graph's; and each entry that is not there, with its place in the list
fn code_files(project: &Config) -> (Vec<String>, Vec<(usize, String)>) {
    let (mut files, mut left_out, mut missing) = (Vec::new(), Vec::new(), Vec::new());
    for (i, entry) in project.citations.iter().flatten().enumerate() {
        let (out, named) = entry.strip_prefix('!').map_or((false, entry.as_str()), |rest| (true, rest));
        let path = resolve1(&project.path(named));
        match std::fs::metadata(&path) {
            Err(_) => missing.push((i, named.to_string())),
            Ok(_) if out => left_out.push(path),
            Ok(m) if m.is_dir() => files.extend(files_in(&path)),
            Ok(_) => files.push(path),
        }
    }
    let mut graphs = Vec::new();
    for folder in project.graph_folders() {
        graph_files(&folder, &mut graphs);
    }
    let graphs: HashSet<String> = graphs.into_iter().collect();
    files.sort();
    files.dedup();
    files.retain(|f| !graphs.contains(f) && !left_out.iter().any(|dir| is_in(f, dir)));
    (files, missing)
}

/// the files of a folder that git does not ignore; where git has none to say, every file but those in the folders the
/// check does not look into
fn files_in(dir: &str) -> Vec<String> {
    let listed = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    if let Ok(listed) = listed
        && listed.status.success()
    {
        let names = String::from_utf8_lossy(&listed.stdout).into_owned();
        let files = names.split('\0').filter(|n| !n.is_empty()).map(|n| join2(dir, n));
        // a file deleted and not yet committed is still listed, and a submodule is a folder
        return files.filter(|f| Path::new(f).is_file()).collect();
    }
    let mut out = Vec::new();
    let mut folders = vec![PathBuf::from(dir)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // a link to a folder is not followed: it may lead back
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() && !SKIP.contains(&name.as_str()) && !name.starts_with('.') {
                folders.push(entry.path());
            } else if kind.is_file() {
                out.push(entry.path().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out
}
