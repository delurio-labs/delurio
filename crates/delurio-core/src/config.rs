//! `delurio.yaml`, the project's file (SPEC.md §14): the release a repository's graphs are held to, and how they are
//! checked, written in one place. A command finds it from the folder it is given up to the repository's root, and reads
//! it as data: nothing in it runs. It is not a graph, and `check` does not load it as one.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::error::At;
use crate::js::Value;
use crate::nodepath::{dirname, join2, relative, resolve1};
use crate::schemas::validate_config;
use crate::sources;
use crate::yaml;

/// the project's file, by its name
pub const FILE: &str = "delurio.yaml";

/// the folder of graphs where the file names none
pub const DEFAULT_GRAPHS: &str = "graphs";

/// the baseline a check reads, beside the file, where the file names none and it exists
pub const DEFAULT_BASELINE: &str = "delurio.baseline.sarif";

/// one exact release, as config.schema.json has it: `x.y.z`, with a pre-release after it if any; no range, no tag, no
/// path, no build
static RELEASE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$").expect("the pattern compiles")
});

/// whether a value names one exact release
pub fn is_release(v: &str) -> bool {
    RELEASE.is_match(v)
}

/// the numbers of `x.y.z` (a pre-release left out), for comparing releases
pub fn numbers(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
    let n = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(n)
}

/// where the application's code is: `check.app`
#[derive(Debug, Clone, PartialEq)]
pub enum App {
    /// a folder, from the file's folder
    Folder(String),
    /// `false`: as --no-app
    None,
}

/// A project's file, read.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// the file, absolute
    pub file: String,
    /// its folder, absolute: every folder it names is from here
    pub dir: String,
    /// the release its graphs are held to, exact
    pub version: String,
    /// where `delurio:` is, for a note or a diagnostic on its line
    pub version_at: At,
    /// `graphs`, as written (from `dir`); None where the file names none
    pub graphs: Option<Vec<String>>,
    pub strict: Option<bool>,
    pub baseline: Option<String>,
    pub app: Option<App>,
    /// `check.citations`, as written (from `dir`): the files and folders whose citations of the graphs are held, one
    /// left out with a `!` before it (SPEC.md §16); None where the file asks for none
    pub citations: Option<Vec<String>>,
    pub kit: Option<String>,
    pub locale: Option<String>,
    /// where the file does not follow config.schema.json: errors of the rule `config`, each its place, its words and
    /// its element (`delurio.yaml#/check/stirct`). A setting that is not as the schema has it is left out above.
    pub problems: Vec<(At, String, String)>,
}

/// Why a project's file cannot be read, at its place: an error of the rule `load`, and no command runs on it.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadError {
    pub file: String,
    pub at: At,
    pub message: String,
}

impl LoadError {
    /// the error as a GNU error line, its file from `from`
    pub fn line(&self, from: &str) -> String {
        format!("{}:{}:{}: error: {} [load]", shown(from, &self.file), self.at.line, self.at.column, self.message)
    }
}

/// a file as a line says it: from the working directory, unless it is above it
pub fn shown(from: &str, file: &str) -> String {
    let rel = relative(&resolve1(from), file);
    if rel.is_empty() { file.to_string() } else { rel }
}

impl Config {
    /// the folders of `graphs` (or `graphs`), absolute
    pub fn graph_folders(&self) -> Vec<String> {
        let written = self.graphs.clone().unwrap_or_else(|| vec![DEFAULT_GRAPHS.to_string()]);
        written.iter().map(|g| self.path(g)).collect()
    }
    /// a path the file names, absolute
    pub fn path(&self, p: &str) -> String {
        crate::nodepath::resolve(&[&self.dir, p])
    }
    /// the place of `delurio:`, as `delurio.yaml:1` from `from`
    pub fn pin_place(&self, from: &str) -> String {
        format!("{}:{}", shown(from, &self.file), self.version_at.line)
    }
    /// the errors of the rule `config`, as GNU error lines, the file from `from`
    pub fn problem_lines(&self, from: &str) -> Vec<String> {
        let file = shown(from, &self.file);
        self.problems
            .iter()
            .map(|(at, said, _)| format!("{file}:{}:{}: error: {said} [config]", at.line, at.column))
            .collect()
    }
}

fn is_file(path: &str) -> bool {
    sources::is_file(path)
}

/// The project's file for `start` (a folder, or a file in one): the nearest `delurio.yaml` at or above it, looked for
/// up to the repository's root (the folder that holds `.git`, a folder or a file) or the file system's. None where
/// there is none.
pub fn find(start: &str) -> Option<String> {
    let mut at = resolve1(start);
    if is_file(&at) {
        at = dirname(&at);
    }
    loop {
        let file = join2(&at, FILE);
        if is_file(&file) {
            return Some(file);
        }
        let up = dirname(&at);
        if sources::exists(&join2(&at, ".git")) || up == at {
            return None;
        }
        at = up;
    }
}

/// a string the map gives at `key`
fn string(v: Option<&Value>) -> Option<String> {
    v?.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// The project's file at `file`, read: an error of the rule `load` where it cannot be read, is not YAML as a graph file
/// is (SPEC.md §1), or names no exact release.
pub fn read(file: &str) -> Result<Config, LoadError> {
    yaml::with_stack(|| read_here(file))
}

/// The folders of a project's graphs, absolute, those that are there: the ones its file names, else `graphs` at the root.
pub fn graph_folders(root: &str) -> Vec<String> {
    let project = find(root).and_then(|file| read(&file).ok());
    let named = project.map(|p| p.graph_folders()).filter(|folders| !folders.is_empty());
    let named = named.unwrap_or_else(|| vec![join2(root, DEFAULT_GRAPHS)]);
    named.into_iter().filter(|folder| Path::new(folder).is_dir()).collect()
}

/// `relative(top, dir)`, read again through the links on the way when it climbs out of `top` (a temporary folder
/// that is a link to another, as on macOS)
pub fn under(top: &str, dir: &str) -> String {
    let rel = relative(top, dir);
    if !rel.starts_with("..") {
        return rel;
    }
    let real = |p: &str| std::fs::canonicalize(p).ok().map(|p| p.to_string_lossy().into_owned());
    match (real(top), real(dir)) {
        (Some(t), Some(d)) => relative(&t, &d),
        _ => rel,
    }
}

fn read_here(file: &str) -> Result<Config, LoadError> {
    let file = resolve1(file);
    let fail = |at: At, message: String| LoadError { file: file.clone(), at, message };
    let start = At { line: 1, column: 1 };
    let text = match sources::read_text(&file) {
        Ok(text) => text,
        Err(e) => return Err(fail(start, format!("cannot be read: {e}"))),
    };
    if let Some(u) = yaml::unsupported(&text) {
        return Err(fail(At { line: u.line, column: u.column }, u.message));
    }
    let value = match yaml::read_yaml(&text) {
        Ok(v) => v,
        Err(e) => return Err(fail(e.line_pos.unwrap_or(start), format!("not YAML: {}", e.first_line()))),
    };
    let Some(map) = value.as_object() else {
        return Err(fail(start, "the file is a map of settings, its first `delurio: <x.y.z>`".to_string()));
    };
    let Some(pinned) = map.get("delurio") else {
        return Err(fail(
            start,
            "names no release: write `delurio: <x.y.z>`, the exact release this repository's graphs are held to"
                .to_string(),
        ));
    };
    let version_at = yaml::key_at(&text, &["delurio"]);
    let version = match pinned.as_str() {
        Some(v) if is_release(v) => v.to_string(),
        _ => {
            return Err(fail(
                version_at,
                format!(
                    "delurio: {} is not one release: write it exact, x.y.z (1.0.0-rc.1 for a pre-release), with no range, tag or path",
                    crate::js::to_js_string(pinned)
                ),
            ));
        }
    };
    let dir = dirname(&file);
    let graphs = match map.get("graphs") {
        Some(Value::String(g)) if !g.is_empty() => Some(vec![g.clone()]),
        Some(Value::Array(gs)) if !gs.is_empty() && gs.iter().all(|g| g.as_str().is_some_and(|s| !s.is_empty())) => {
            Some(gs.iter().filter_map(|g| g.as_str().map(str::to_string)).collect())
        }
        _ => None,
    };
    let check = map.get("check");
    let page = map.get("page");
    let app = match check.and_then(|c| c.get("app")) {
        Some(Value::Bool(false)) => Some(App::None),
        Some(Value::String(a)) if !a.is_empty() => Some(App::Folder(a.clone())),
        _ => None,
    };
    let citations = check.and_then(|c| c.get_array("citations")).and_then(|list| {
        list.iter().map(|e| e.as_str().filter(|s| !s.trim_start_matches('!').is_empty()).map(str::to_string)).collect()
    });
    Ok(Config {
        file: file.clone(),
        dir,
        version,
        version_at,
        graphs,
        strict: check.and_then(|c| c.get("strict")).and_then(Value::as_bool),
        baseline: string(check.and_then(|c| c.get("baseline"))),
        app,
        citations,
        kit: string(page.and_then(|p| p.get("kit"))),
        locale: string(page.and_then(|p| p.get("locale"))),
        problems: {
            let mut found = validate_config(&text);
            found.sort_by_key(|a| a.0);
            found
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a folder of files under the temporary folder, for a test of its own
    pub(crate) fn tree(files: &[(&str, &str)]) -> String {
        let root = std::env::temp_dir().join(format!(
            "delurio-config-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        for (name, text) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        root.to_string_lossy().into_owned()
    }

    #[test]
    fn a_file_that_nests_deep_is_read_or_refused_on_any_stack() {
        let nested = |n: usize| format!("delurio: 0.27.0\na: {}1{}\n", "{a: ".repeat(n), "}".repeat(n));
        let root = tree(&[("delurio.yaml", &nested(999)), ("deeper/delurio.yaml", &nested(100_000))]);
        // as small as a thread of a pool has on any system
        let on_little = std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(move || (read(&join2(&root, "delurio.yaml")), read(&join2(&root, "deeper/delurio.yaml"))));
        let (deep, deeper) = on_little.unwrap().join().unwrap();
        assert_eq!(deep.unwrap().version, "0.27.0");
        assert!(deeper.unwrap_err().message.starts_with("not YAML: Maximum call stack size exceeded"));
    }

    #[test]
    fn releases() {
        for v in ["0.27.0", "1.0.0-rc.1", "10.20.30"] {
            assert!(is_release(v), "{v}");
        }
        for v in ["^0.27.0", "~0.27.0", "0.27", "latest", "v0.27.0", "0.27.x", "", "01.2.3", "0.27.0+build", "../cli"] {
            assert!(!is_release(v), "{v}");
        }
        assert_eq!(numbers("0.26.1"), Some((0, 26, 1)));
        assert_eq!(numbers("1.2.3-rc.1"), Some((1, 2, 3)));
    }

    #[test]
    fn found_from_the_folder_up_to_the_repository_s_root() {
        let root = tree(&[
            (".git/HEAD", ""),
            ("delurio.yaml", "delurio: 0.27.0\n"),
            ("graphs/shop/flow.yaml", ""),
            ("products/b/delurio.yaml", "delurio: 0.26.1\n"),
            ("products/b/graphs/x/flow.yaml", ""),
        ]);
        assert_eq!(find(&join2(&root, "graphs/shop")), Some(join2(&root, "delurio.yaml")));
        assert_eq!(find(&join2(&root, "graphs/shop/flow.yaml")), Some(join2(&root, "delurio.yaml")));
        // the nearest wins: a product held to another release
        assert_eq!(find(&join2(&root, "products/b/graphs/x")), Some(join2(&root, "products/b/delurio.yaml")));
        // the repository's root ends the search, whether .git is a folder or a file (a worktree's)
        let outer = tree(&[("delurio.yaml", "delurio: 0.1.0\n"), ("inner/.git", "gitdir: elsewhere\n")]);
        assert_eq!(find(&join2(&outer, "inner")), None);
    }

    #[test]
    fn read_with_its_settings() {
        let root = tree(&[(
            "delurio.yaml",
            "# the project's file\ndelurio: 0.27.0\ngraphs: [graphs, apps/web/test]\ncheck:\n  strict: true\n  baseline: graphs/delurio.baseline.sarif\n  app: false\n  citations: [apps, \"!apps/x.test.ts\"]\npage:\n  kit: kits/acme\n  locale: tr\n",
        )]);
        let c = read(&join2(&root, "delurio.yaml")).unwrap();
        assert_eq!(c.version, "0.27.0");
        assert_eq!(c.version_at, At { line: 2, column: 1 });
        assert_eq!(c.graphs, Some(vec!["graphs".to_string(), "apps/web/test".to_string()]));
        assert_eq!(c.graph_folders(), [join2(&root, "graphs"), join2(&root, "apps/web/test")]);
        assert_eq!((c.strict, c.baseline.as_deref()), (Some(true), Some("graphs/delurio.baseline.sarif")));
        assert_eq!(c.app, Some(App::None));
        assert_eq!(c.citations, Some(vec!["apps".to_string(), "!apps/x.test.ts".to_string()]));
        assert_eq!((c.kit.as_deref(), c.locale.as_deref()), (Some("kits/acme"), Some("tr")));
        assert!(c.problems.is_empty(), "{:?}", c.problems);
        assert_eq!(c.pin_place(&root), "delurio.yaml:2");

        let only = tree(&[("delurio.yaml", "delurio: 1.0.0-rc.1\ngraphs: specs\ncheck: { app: ./src }\n")]);
        let c = read(&join2(&only, "delurio.yaml")).unwrap();
        assert_eq!(c.graph_folders(), [join2(&only, "specs")]);
        assert_eq!(c.app, Some(App::Folder("./src".into())));
        assert_eq!((c.strict, c.baseline, c.kit), (None, None, None));
    }

    #[test]
    fn a_key_it_does_not_know_is_an_error_of_the_rule_config() {
        let root = tree(&[("delurio.yaml", "delurio: 0.27.0\ncheck:\n  stirct: true\n  app: 3\nlocale: en\n")]);
        let c = read(&join2(&root, "delurio.yaml")).unwrap();
        let lines = c.problem_lines(&root);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(
            lines[0],
            "delurio.yaml:3:3: error: check: \"stirct\" is not a key here; did you mean \"strict\"? [config]"
        );
        assert!(lines[0].ends_with("[config]"), "{lines:?}");
        assert!(lines.iter().any(|l| l.starts_with("delurio.yaml:4:")), "{lines:?}");
        assert_eq!(lines[2], "delurio.yaml:5:1: error: the file: \"locale\" is not a key here [config]");
        assert_eq!((c.strict, c.app), (None, None));
    }

    #[test]
    fn what_cannot_be_read_is_a_load_error_at_its_line() {
        let cases = [
            ("graphs: [graphs]\n", 1, "names no release"),
            ("delurio: ^0.27.0\n", 1, "delurio: ^0.27.0 is not one release"),
            ("check: {}\ndelurio: 0.27\n", 2, "delurio: 0.27 is not one release"),
            ("delurio: latest\n", 1, "delurio: latest is not one release"),
            ("delurio: &v 0.27.0\n", 1, "unsupported YAML"),
            ("delurio: 0.27.0\n  graphs: [\n", 1, "not YAML"),
            ("- delurio\n", 1, "the file is a map of settings"),
        ];
        for (text, line, said) in cases {
            let root = tree(&[("delurio.yaml", text)]);
            let e = read(&join2(&root, "delurio.yaml")).unwrap_err();
            assert_eq!(e.at.line, line, "{text}: {e:?}");
            assert!(e.message.starts_with(said), "{text}: {}", e.message);
            assert!(e.line(&root).starts_with(&format!("delurio.yaml:{line}:")), "{}", e.line(&root));
            assert!(e.line(&root).ends_with("[load]"));
        }
    }
}
