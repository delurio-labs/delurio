//! `delurio claims --base <ref>`: what a change must answer before it merges (SPEC.md §15). The change is read from a
//! checkout as `delurio affected` reads it; what is held is `delurio_core::claims_change`. The claims themselves, held
//! to their sources and their flows, are `delurio check`'s.

use delurio_core::affected::Change;
use delurio_core::affected::Tree;
use delurio_core::check::count;
use delurio_core::claims_change::{Answer, Finding, Said, answer_of, description_of, graphs_untouched, pending_added};
use delurio_core::config::under;
use delurio_core::nodepath::{cwd, join2, relative, resolve, resolve1};

use crate::affected::{read_change, top_of};

pub const CLAIMS_USAGE: &str =
    "  delurio claims [<folder>...] --base <ref> [--head <ref>] [--repo <checkout>] [--app <dir>] [--description <file>]
    fails a change, from the merge base of <ref> and --head, that adds a pending entry to claims.yaml, or that changes
    code a graph names with `source:` and no file of that graph (SPEC.md §15); without --head, the working tree and the
    files git does not ignore. --description is the change's description, as text or as the event GitHub gives a
    workflow ($GITHUB_EVENT_PATH): a line \"Graph: unchanged — <reason>\" in it lets the graphs stay as they are.
    Exits 0 when nothing is left to answer, 2 when something is, 1 when it cannot say";

const WITH_VALUE: [&str; 5] = ["--base", "--head", "--repo", "--app", "--description"];

/// `delurio claims <args>`: 0 when the change answers everything, 2 when it does not, 1 when that cannot be said
pub fn claims_main(args: &[String]) -> i32 {
    match run(args) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("error: {why}");
            1
        }
    }
}

fn run(args: &[String]) -> Result<i32, String> {
    let mut given: Vec<(&str, &str)> = Vec::new();
    let mut folders: Vec<&str> = Vec::new();
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        if let Some(name) = WITH_VALUE.into_iter().find(|n| *n == word) {
            let value = words.next().filter(|v| !v.starts_with("--"));
            given.push((name, value.ok_or_else(|| format!("{name} needs a value"))?));
        } else if word.starts_with("--") {
            return Err(format!("claims has no option {word}\nusage:\n{CLAIMS_USAGE}"));
        } else {
            folders.push(word);
        }
    }
    let flag = |name: &str| given.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
    let Some(base) = flag("--base") else { return Err(format!("claims needs --base\nusage:\n{CLAIMS_USAGE}")) };
    let repo = resolve1(flag("--repo").unwrap_or("."));
    let top = top_of(&repo).ok_or_else(|| format!("{repo} is not a git checkout"))?;
    let in_repo = |given: &str| {
        let path = under(&top, &resolve(&[&repo, given]));
        if path.starts_with("..") { Err(format!("{given} is outside the repository")) } else { Ok(path) }
    };
    let app = in_repo(flag("--app").unwrap_or("."))?;
    let answer = match flag("--description") {
        None => Answer::None,
        Some(file) => {
            answer_of(&description_of(&std::fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))?))
        }
    };
    if folders.is_empty() {
        folders.push("graphs");
    }

    let read = read_change(&top, base, flag("--head"));
    let (mut pending, mut untouched): (Vec<Finding>, Vec<Finding>) = (Vec::new(), Vec::new());
    for folder in folders {
        let graphs = in_repo(folder)?;
        if read.head.files(&graphs).is_empty() {
            return Err(format!("{folder} has no files in {}", read.label.head));
        }
        let change = Change {
            why: read.why.clone(),
            ..Change::new(&graphs, read.head.as_ref(), read.base.as_ref().map(|b| b as &dyn Tree), read.files.clone())
        };
        pending.extend(pending_added(&change)?);
        untouched.extend(graphs_untouched(&change, &app)?);
    }
    let from_here = |file: &str| relative(&cwd(), &join2(&top, file));
    let print = |s: &Said, level: &str, rule: &str| {
        println!("{}:{}:{}: {level}: {}{rule}", from_here(&s.file), s.line, s.column, s.message);
    };
    // one folder inside another gives its findings once
    let mut findings: Vec<Finding> = Vec::new();
    let excused = matches!(answer, Answer::Unchanged(_));
    let graphs = untouched.len();
    for f in pending.into_iter().chain(untouched.into_iter().filter(|_| !excused)) {
        if !findings.contains(&f) {
            findings.push(f);
        }
    }
    for f in &findings {
        print(&f.at, "error", &format!(" [{}]", f.rule));
        for n in &f.notes {
            print(n, "note", "");
        }
    }
    match &answer {
        Answer::Unchanged(reason) if graphs > 0 => {
            eprintln!(
                "delurio claims: note: the code of {} changed and the graphs stay: {reason}",
                count(graphs, "graph")
            );
        }
        Answer::TooShort if graphs > 0 => {
            eprintln!(
                "delurio claims: note: the description's Graph: unchanged line gives no reason of 10 characters or more"
            );
        }
        _ => {}
    }
    let code = if findings.is_empty() { 0 } else { 2 };
    eprintln!("delurio claims: {}; exit {code}", count(findings.len(), "error"));
    Ok(code)
}
