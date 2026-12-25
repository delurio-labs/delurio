//! What a change must answer before it merges (SPEC.md §15): a pending entry it adds to a product's claims, and code it
//! changes without the graph that names it, unless its description says why the graph stays. `delurio claims --base`
//! reads the change from a checkout; everything here is read through its trees.

use std::collections::HashSet;

use crate::affected::unanswered::{Unanswered, unanswered};
use crate::affected::{Change, inside};
use crate::claims::{Pending, pending_of};
use crate::domain::is_domain_text;
use crate::error::At;
use crate::js::{self, Value};
use crate::nodepath::basename;
use crate::schemas::CLAIMS_FILE;
use crate::yaml::{key_at, read_yaml};

pub const PENDING_ADDED: &str = "claim-pending-added";
pub const GRAPH_UNTOUCHED: &str = "graph-untouched";

/// the fewest characters of a reason
const REASON: usize = 10;
/// the anchors a finding gives a note each; the rest are counted
const NOTED: usize = 5;

/// a place in a graph file, repository-relative, and what is said there
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub rule: &'static str,
    pub at: Said,
    pub notes: Vec<Said>,
}

/// what a change's description says of its graphs
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// it has no `Graph: unchanged` line
    None,
    /// the line gives no reason, or one shorter than `REASON` characters
    TooShort,
    Unchanged(String),
}

/// the text of a change's description: the file's own, or, where the file is the event GitHub gives a workflow
/// (`GITHUB_EVENT_PATH`), its pull request's body; the event of a push has none
pub fn description_of(file: &str) -> String {
    match js::json_parse(file) {
        Ok(Value::Object(event)) => {
            event.get("pull_request").and_then(|p| p.get_str("body")).unwrap_or_default().to_string()
        }
        _ => file.to_string(),
    }
}

/// a line `Graph: unchanged — <reason>` of a description; what a template says inside `<!-- -->` is no line of it
pub fn answer_of(description: &str) -> Answer {
    let mut shown = String::new();
    let mut rest = description;
    while let Some(open) = rest.find("<!--") {
        shown.push_str(&rest[..open]);
        rest = rest[open..].find("-->").map_or("", |close| &rest[open + close + 3..]);
    }
    shown.push_str(rest);
    let mut answer = Answer::None;
    for line in shown.lines() {
        let line = line.trim().trim_start_matches(['-', '*']).trim_start();
        let Some(said) = after_word(line, "graph:").and_then(|l| after_word(l, "unchanged")) else { continue };
        let reason = said.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '—' | '–' | '-' | ':')).trim();
        if reason.chars().count() >= REASON {
            return Answer::Unchanged(reason.to_string());
        }
        answer = Answer::TooShort;
    }
    answer
}

/// what follows `word` at the start of a line, whatever its case
fn after_word<'l>(line: &'l str, word: &str) -> Option<&'l str> {
    let head = line.get(..word.len())?;
    head.eq_ignore_ascii_case(word).then(|| line[word.len()..].trim_start())
}

fn place(text: &str, path: &[&str]) -> (usize, usize) {
    let At { line, column } = key_at(text, path);
    (line, column)
}

/// the pending entries the change adds to the claims of its graphs folder: those that were not pending before it. A
/// claims file the change brings, or one that had no `sources` before it, starts with the pending entries it has.
pub fn pending_added(change: &Change<'_>) -> Result<Vec<Finding>, String> {
    let why = || change.why.clone().unwrap_or_else(|| "the change cannot be read".to_string());
    let (Some(base), Some(files)) = (change.base, change.files.as_ref().filter(|_| change.complete)) else {
        return Err(why());
    };
    let mut out = Vec::new();
    for file in change.head.files(&change.graphs) {
        if basename(&file) != CLAIMS_FILE || !inside(&change.graphs, &file) {
            continue;
        }
        let Some(text) = change.head.read(&file).filter(|t| !is_domain_text(t)) else { continue };
        let before = files.iter().find(|f| f.path == file).and_then(|f| f.from.clone()).unwrap_or_else(|| file.clone());
        let Some(before_text) = base.read(&before) else { continue };
        let no_registry = read_yaml(&before_text).map_err(|e| format!("{before} did not load ({})", e.first_line()))?;
        if no_registry.get("sources").is_none() {
            continue;
        }
        let read = |text: &str, at: &str| pending_of(text).map_err(|e| format!("{at} does not load ({e})"));
        let had: HashSet<(String, String)> =
            read(&before_text, &before)?.into_iter().map(|p| (p.source, p.shape)).collect();
        for Pending { source, entry, shape } in read(&text, &file)? {
            if had.contains(&(source.clone(), shape)) {
                continue;
            }
            let (line, column) = place(&text, &["claims", &source, &entry, "pending"]);
            let message = format!(
                "{entry} of {source} is pending, and was not before this change: the pending entries only shrink, so draw its flow and claim it, or class it"
            );
            out.push(Finding {
                rule: PENDING_ADDED,
                at: Said { file: file.clone(), line, column, message },
                notes: Vec::new(),
            });
        }
    }
    Ok(out)
}

/// each graph whose code the change touches while none of its own files changes, with its anchors there
pub fn graphs_untouched(change: &Change<'_>, app: &str) -> Result<Vec<Finding>, String> {
    let said = |a: &crate::affected::unanswered::TouchedAnchor, message: String| {
        let text = change.head.read(&a.file).unwrap_or_default();
        let path: Vec<&str> = a.path.iter().map(String::as_str).collect();
        let (line, column) = place(&text, &path);
        Said { file: a.file.clone(), line, column, message }
    };
    let finding = |u: Unanswered| {
        let first = u.anchors.first()?;
        let n = u.anchors.len();
        let message = format!(
            "the code of the {} {} changed ({n} of its source anchors), and none of its files did: bring the graph up to date, or say why it stays in the change's description, on a line \"Graph: unchanged — <reason>\"",
            u.what, u.id
        );
        let mut notes: Vec<Said> = u.anchors.iter().take(NOTED).map(|a| said(a, a.say.clone())).collect();
        if n > NOTED {
            notes.push(said(&u.anchors[NOTED], format!("and {} more", n - NOTED)));
        }
        Some(Finding { rule: GRAPH_UNTOUCHED, at: said(first, message), notes })
    };
    Ok(unanswered(change, app)?.into_iter().filter_map(finding).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::affected::{ChangeStatus, ChangedFile, Hunk, MapTree};

    #[test]
    fn what_a_description_says_of_its_graphs() {
        let yes = |d: &str, reason: &str| assert_eq!(answer_of(d), Answer::Unchanged(reason.into()), "{d}");
        yes("Fixes #3\r\n\r\nGraph: unchanged — only a rename of a helper\r\n", "only a rename of a helper");
        yes("- graph: Unchanged - a log line was added", "a log line was added");
        yes("Graph: unchanged: günlük satırı eklendi", "günlük satırı eklendi");
        assert_eq!(answer_of("Graph: unchanged — kısa"), Answer::TooShort);
        assert_eq!(answer_of("Graph: unchanged"), Answer::TooShort);
        assert_eq!(answer_of("The graph: it moved"), Answer::None);
        // a template's own comment answers nothing, closed or not
        assert_eq!(answer_of("<!-- Graph: unchanged — why it stays as it is -->\n"), Answer::None);
        assert_eq!(answer_of("<!--\nGraph: unchanged — why it stays as it is\n"), Answer::None);
        yes("<!-- the graph line -->Graph: unchanged — the words of a comment", "the words of a comment");
    }

    #[test]
    fn a_description_from_github_s_event() {
        assert_eq!(description_of(r#"{"pull_request":{"body":"Graph: x"}}"#), "Graph: x");
        assert_eq!(description_of(r#"{"pull_request":{"body":null}}"#), "");
        assert_eq!(description_of(r#"{"ref":"refs/heads/main"}"#), "");
        assert_eq!(description_of("Graph: x\n"), "Graph: x\n");
    }

    fn tree(files: &[(&str, &str)]) -> MapTree {
        MapTree::new(files.iter().map(|(p, t)| (p.to_string(), t.to_string())))
    }

    fn changed(path: &str, line: u64) -> ChangedFile {
        let hunk = Hunk { old_start: line, old_lines: 1, new_start: line, new_lines: 1 };
        ChangedFile { path: path.into(), from: None, status: ChangeStatus::Modified, hunks: Some(vec![hunk]) }
    }

    fn registry(entries: &str) -> String {
        format!(
            "schema: delurio-graph/0\nkind: claims\nid: x\nsources:\n  api: {{ openapi: api.json }}\nclaims:\n  api:\n{entries}"
        )
    }

    #[test]
    fn the_pending_entries_only_shrink() {
        let one = "    GET /a/{id}: { pending: { issue: 1, until: 2027-01-31 } }\n";
        let two = "    GET /b: { pending: { issue: 2, until: 2027-01-31 } }\n";
        let added = |before: &str, after: &str| {
            let (base, head) = (tree(&[("graphs/claims.yaml", before)]), tree(&[("graphs/claims.yaml", after)]));
            let files = vec![changed("graphs/claims.yaml", 9)];
            let found = pending_added(&Change::new("graphs", &head, Some(&base), Some(files))).unwrap();
            found
                .iter()
                .map(|f| (f.at.line, f.at.message.split(' ').take(2).collect::<Vec<_>>().join(" ")))
                .collect::<Vec<_>>()
        };
        let both = registry(&format!("{one}{two}"));
        assert_eq!(added(&registry(one), &both), [(9, "GET /b".to_string())]);
        assert!(added(&both, &registry(two)).is_empty(), "one taken out");
        // a later day, another issue and another name of a parameter are the entry it was
        let later = registry("    GET /a/{key}: { pending: { issue: 7, until: 2027-02-28 } }\n");
        assert!(added(&registry(one), &later).is_empty());
        // one that had another class is pending now
        assert_eq!(added(&registry("    GET /b: { system: health }\n"), &registry(two)).len(), 1);
        // the file before was no registry of this form: the first one starts with what it has
        assert!(added("schema: delurio-graph/0\nkind: claims\noperations: {}\n", &both).is_empty());
        let head = tree(&[("graphs/claims.yaml", &both)]);
        let new = Change::new("graphs", &head, None, None);
        assert!(pending_added(&new).is_err(), "a change that cannot be read adds nothing known");
    }

    const FLOW: &str = "schema: delurio-graph/0\nkind: flow\nid: shop.pay\ninitial: a\nstates:\n  a: { source: \"src/pay.ts:10\", on: { GO: b } }\n  b: { type: final, source: src/done.ts }\n";

    #[test]
    fn code_that_changed_without_its_graph() {
        let head = tree(&[("graphs/pay/flow.yaml", FLOW), ("graphs/pay/README.md", "x")]);
        let found = |files: Vec<ChangedFile>, app: &str| {
            let change = Change::new("graphs", &head, Some(&head), Some(files));
            graphs_untouched(&change, app).unwrap()
        };
        let one = found(vec![changed("src/pay.ts", 10)], "");
        assert_eq!(one.len(), 1);
        assert_eq!(
            (one[0].rule, one[0].at.file.as_str(), one[0].at.line),
            (GRAPH_UNTOUCHED, "graphs/pay/flow.yaml", 6)
        );
        assert_eq!(one[0].notes.len(), 1);
        // another line of the file is not the anchor's; a file named whole is, wherever it changed
        assert!(found(vec![changed("src/pay.ts", 40)], "").is_empty());
        assert_eq!(found(vec![changed("src/done.ts", 40)], "").len(), 1);
        // a file of the graph changed with it, and words for people beside it are no such file
        assert!(found(vec![changed("src/pay.ts", 10), changed("graphs/pay/flow.yaml", 1)], "").is_empty());
        assert_eq!(found(vec![changed("src/pay.ts", 10), changed("graphs/pay/README.md", 1)], "").len(), 1);
        // the application in a folder of the repository
        assert_eq!(found(vec![changed("apps/web/src/pay.ts", 10)], "apps/web").len(), 1);
        assert!(found(vec![changed("src/pay.ts", 10)], "apps/web").is_empty());
        // a graph that does not load answers nothing
        let broken = tree(&[("graphs/pay/flow.yaml", "id: [\n")]);
        let change = Change::new("graphs", &broken, Some(&head), Some(vec![changed("src/pay.ts", 10)]));
        assert!(graphs_untouched(&change, "").is_err());
    }
}
