//! `delurio extract`: the part of a domain that a project's code declares (SPEC.md §5, Generated from the code). It
//! reads `domain.extract.yaml` beside a domain, asks the project's own Drizzle tables and Zod schemas what they declare,
//! and writes `entities.generated.yaml` and `schemas.generated.yaml`; `--check` writes nothing and says where the
//! committed files differ.
//!
//! It is the one command that runs a project's code, so it is a crate of its own: the checker, the editor's language
//! server and the page depend on `delurio-core`, which starts no Node. The code runs in `node.rs`'s child alone.

mod build;
mod config;
mod names;
mod node;
mod write;

use std::path::Path;

use delurio_core::config::shown;
use delurio_core::domain::{GENERATED_HEADER, is_domain_text};
use delurio_core::nodepath::{dirname, join2, resolve1};
use delurio_core::schemas::EXTRACT_FILE;
use similar::TextDiff;

use crate::config::Config;

pub const EXTRACT_USAGE: &str = "  delurio extract [<folder>...] [--check] [--app <dir>]
    runs the modules each domain.extract.yaml under the folders (default: graphs) names, in the project's own Node with
    no network, no write and no variable of the environment, and writes the part of the domain its Drizzle tables and
    Zod schemas declare: entities.generated.yaml and schemas.generated.yaml, beside it. --app: the application's
    repository root, from which the modules are named (default: the working directory); --check writes nothing, prints
    how the committed files differ from the code, and exits 2 where they do";

/// the files `extract` owns, beside `domain.extract.yaml`: the tables' and the schemas'
const ENTITIES: &str = "entities.generated.yaml";
const SCHEMAS: &str = "schemas.generated.yaml";

/// `delurio extract <args>`: the exit code. 0: written, or `--check` found no difference; 1: it could not run; 2:
/// `--check` found a difference.
pub fn extract_main(args: &[String]) -> i32 {
    let mut check = false;
    let mut app = None;
    let mut folders = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--check" => check = true,
            "--app" => match words.next() {
                Some(dir) => app = Some(dir.clone()),
                None => return usage("--app needs a folder"),
            },
            flag if flag.starts_with("--") => return usage(&format!("unknown option {flag}")),
            folder => folders.push(folder.to_string()),
        }
    }
    if folders.is_empty() {
        folders.push("graphs".to_string());
    }
    let mut files = Vec::new();
    for folder in &folders {
        if !Path::new(folder).is_dir() {
            eprintln!("delurio extract: {folder} is not a folder");
            return 1;
        }
        find(&resolve1(folder), &mut files);
    }
    files.sort();
    files.dedup();
    if files.is_empty() {
        eprintln!(
            "delurio extract: no {EXTRACT_FILE} under {} (SPEC.md §5, Generated from the code)",
            folders.join(", ")
        );
        return 1;
    }
    let root = resolve1(app.as_deref().unwrap_or("."));
    let mut code = 0;
    for file in &files {
        match extract(file, &root, check) {
            Ok(true) => {}
            Ok(false) => code = code.max(2),
            Err(why) => {
                for line in why {
                    eprintln!("{line}");
                }
                return 1;
            }
        }
    }
    code
}

fn usage(why: &str) -> i32 {
    eprintln!("{why}\nusage:\n{EXTRACT_USAGE}");
    1
}

/// every `domain.extract.yaml` under a folder; a hidden folder and `node_modules` hold none
fn find(dir: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = join2(dir, &name);
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if !name.starts_with('.') && name != "node_modules" {
                find(&path, out);
            }
        } else if name == EXTRACT_FILE {
            out.push(path);
        }
    }
}

/// One domain's generated files, written or held to the ones there are: whether they are what the code gives. The
/// error is the lines that say why it could not run.
fn extract(file: &str, root: &str, check: bool) -> Result<bool, Vec<String>> {
    let config = Config::read(file)?;
    let said = |why: String| vec![format!("{}: {why}", shown(".", file))];
    let declared = node::declared(&config, root).map_err(said)?;
    let built = build::build(&config, &declared).map_err(said)?;
    for note in &built.notes {
        eprintln!("{}: note: {note}", shown(".", file));
    }
    let dir = dirname(file);
    let mut same = true;
    for (name, doc) in [(ENTITIES, &built.entities), (SCHEMAS, &built.schemas)] {
        let path = join2(&dir, name);
        let there = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(vec![format!("{}: cannot be read: {e}", shown(".", &path))]),
        };
        if there.as_ref().is_some_and(|text| is_domain_text(text) && !text.starts_with(GENERATED_HEADER)) {
            return Err(vec![format!(
                "{}: is not a file delurio extract wrote (its first line says so), and extract writes one of this name: rename it",
                shown(".", &path)
            )]);
        }
        let text = doc.as_ref().map(|doc| write::document(GENERATED_HEADER, doc));
        if there == text {
            continue;
        }
        same = false;
        if check {
            print!("{}", difference(&shown(".", &path), there.as_deref(), text.as_deref()));
            continue;
        }
        let done = match &text {
            Some(text) => std::fs::write(&path, text),
            // the configuration names no such modules any more
            None => std::fs::remove_file(&path),
        };
        done.map_err(|e| vec![format!("{}: cannot be written: {e}", shown(".", &path))])?;
        println!("{} {}", if text.is_some() { "wrote" } else { "removed" }, shown(".", &path));
    }
    if check && !same {
        eprintln!(
            "{}: the generated files are not what the code declares: run `delurio extract` and commit what it writes",
            shown(".", file)
        );
    } else if same {
        println!("{}: {}: the generated files are what the code declares", shown(".", file), built.counted());
    }
    Ok(same || !check)
}

/// the committed file against what the code gives, as a unified diff
fn difference(name: &str, there: Option<&str>, now: Option<&str>) -> String {
    let side = |text: Option<&str>, prefix: &str| match text {
        Some(_) => format!("{prefix}/{name}"),
        None => "/dev/null".to_string(),
    };
    TextDiff::from_lines(there.unwrap_or(""), now.unwrap_or(""))
        .unified_diff()
        .context_radius(3)
        .header(&side(there, "a"), &side(now, "b"))
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difference_is_a_unified_diff() {
        assert_eq!(
            difference("e.yaml", Some("a\nb\n"), Some("a\nc\n")),
            "--- a/e.yaml\n+++ b/e.yaml\n@@ -1,2 +1,2 @@\n a\n-b\n+c\n"
        );
        assert!(difference("e.yaml", None, Some("a\n")).starts_with("--- /dev/null\n+++ b/e.yaml\n"));
    }
}
