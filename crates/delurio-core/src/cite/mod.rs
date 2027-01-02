//! Citations: a part of a graph named from outside it (SPEC.md §16), and the one resolver behind `delurio cite` and
//! what `check` holds. This module reads the forms, in a text or as one argument; `graphs` finds what a citation names
//! in a project's graphs, or the names nearest to it; `clause` gives a part's text, digest and steps; `at` finds the
//! parts that lines of a graph file are in, and `blocks` the functions of a file of code; `hold` is `check`'s three rules.

pub mod at;
pub mod blocks;
pub mod clause;
pub mod graphs;
pub mod hold;

use std::sync::LazyLock;

use regex::Regex;

/// which graphs a citation looks in: `F(..)`, `D:` or `N:`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Space {
    Flow,
    Domain,
    Nav,
}

/// A citation, read: the graph it names (always for a flow) and the part of it (none for a whole flow).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cited {
    pub space: Space,
    pub graph: Option<String>,
    pub name: Option<String>,
}

impl Cited {
    /// the citation as SPEC.md §16 writes it
    pub fn text(&self) -> String {
        spelled(self.space, self.graph.as_deref(), self.name.as_deref())
    }
}

/// a citation of `name` in `graph`, as SPEC.md §16 writes it
pub fn spelled(space: Space, graph: Option<&str>, name: Option<&str>) -> String {
    let name = name.unwrap_or_default();
    match (space, graph) {
        (Space::Flow, g) if name.is_empty() => format!("F({})", g.unwrap_or_default()),
        (Space::Flow, g) => format!("F({}) `{name}`", g.unwrap_or_default()),
        (Space::Domain, Some(g)) => format!("D:{g}/{name}"),
        (Space::Domain, None) => format!("D:{name}"),
        (Space::Nav, Some(g)) => format!("N:{g}/{name}"),
        (Space::Nav, None) => format!("N:{name}"),
    }
}

/// a citation found in a text
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention<'t> {
    /// where it starts, in bytes
    pub at: usize,
    /// as it is written
    pub text: &'t str,
    /// what it cites; None where it cites a line (`D:933`), which names nothing
    pub cited: Option<Cited>,
}

const GRAPH: &str = r"[A-Za-z0-9][A-Za-z0-9_.-]*";
const WORD: &str = r"[A-Za-z][A-Za-z0-9_]*(?:-[A-Za-z0-9_]+)*";

fn compiled(pattern: &str) -> Regex {
    Regex::new(&pattern.replace("GRAPH", GRAPH).replace("WORD", WORD)).expect("the pattern compiles")
}

static START: LazyLock<Regex> = LazyLock::new(|| compiled(r"[DN]:|F\("));
static FLOW: LazyLock<Regex> = LazyLock::new(|| compiled(r"^F\((GRAPH)\)(?:(?: |\r?\n)`([^`\r\n]+)`)?"));
static FLOW_LINE: LazyLock<Regex> = LazyLock::new(|| compiled(r"^F\(GRAPH\):[0-9]+(?:-[0-9]+)?"));
static OTHER_LINE: LazyLock<Regex> = LazyLock::new(|| compiled(r"^[DN]:(?:GRAPH/)?[0-9]+(?:-[0-9]+)?"));
static DOMAIN: LazyLock<Regex> = LazyLock::new(|| compiled(r"^D:(?:(GRAPH)/)?(WORD(?:\.[A-Za-z0-9_]+)*)"));
static NAV: LazyLock<Regex> = LazyLock::new(|| compiled(r"^N:(?:(GRAPH)/)?((?:frame:)?WORD(?:->(?:frame:)?WORD)?)"));
/// a flow's part as an argument gives it, its backticks left out or not
static FLOW_ARGUMENT: LazyLock<Regex> = LazyLock::new(|| compiled(r"^F\((GRAPH)\)(?:\s+(?:`([^`]+)`|([^`\s]+)))?$"));

/// what stands before a citation is no letter, digit, `_`, `$`, `.` or `-`: `CSRF_TOKEN:x` holds none
fn may_follow(before: Option<char>) -> bool {
    before.is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | '-')))
}

/// `D:` or `N:` and what follows it, read; the length it takes
fn other(rest: &str) -> Option<(usize, Cited)> {
    let (space, pattern) = if rest.starts_with('D') { (Space::Domain, &DOMAIN) } else { (Space::Nav, &NAV) };
    let m = pattern.captures(rest)?;
    let cited =
        Cited { space, graph: m.get(1).map(|g| g.as_str().to_string()), name: Some(m.get(2)?.as_str().to_string()) };
    Some((m.get(0)?.end(), cited))
}

/// every citation in a text, in order (SPEC.md §16, In a text)
pub fn mentions(text: &str) -> Vec<Mention<'_>> {
    let mut out = Vec::new();
    for start in START.find_iter(text) {
        let at = start.start();
        if !may_follow(text[..at].chars().next_back()) {
            continue;
        }
        let rest = &text[at..];
        let flow = rest.starts_with('F');
        let line = if flow { FLOW_LINE.find(rest) } else { OTHER_LINE.find(rest) };
        // `D:5xx` cites no line
        if let Some(line) = line.filter(|l| !rest[l.end()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')) {
            out.push(Mention { at, text: line.as_str(), cited: None });
            continue;
        }
        let found = if flow {
            FLOW.captures(rest).and_then(|m| {
                let part = |i: usize| m.get(i).map(|x| x.as_str().to_string());
                Some((m.get(0)?.end(), Cited { space: Space::Flow, graph: part(1), name: part(2) }))
            })
        } else {
            other(rest)
        };
        // `N:frame:<frame>` and `N:desktop/${page}` say how a citation is written, and cite nothing
        let is_form = |end: usize| rest[end..].strip_prefix([':', '/']).is_some_and(|r| r.starts_with(['<', '{', '$']));
        if let Some((end, cited)) = found.filter(|(end, _)| !is_form(*end)) {
            out.push(Mention { at, text: &rest[..end], cited: Some(cited) });
        }
    }
    out
}

/// One citation given as an argument, whole: the backticks may be left out, as a shell runs what stands between them.
pub fn argument(text: &str) -> Option<Cited> {
    let text = text.trim();
    if text.starts_with('F') {
        let m = FLOW_ARGUMENT.captures(text)?;
        let part = |i: usize| m.get(i).map(|x| x.as_str().to_string());
        return Some(Cited { space: Space::Flow, graph: part(1), name: part(2).or_else(|| part(3)) });
    }
    if !text.starts_with("D:") && !text.starts_with("N:") {
        return None;
    }
    other(text).filter(|(end, _)| *end == text.len()).map(|(_, cited)| cited)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Vec<String> {
        mentions(text).into_iter().map(|m| m.cited.map_or_else(|| format!("line {}", m.text), |c| c.text())).collect()
    }

    #[test]
    fn citations_in_a_text() {
        assert_eq!(
            said("drawn only (F(review.approve) `mayDecide`), refused by D:approveRevision.NOT_ALLOWED."),
            ["F(review.approve) `mayDecide`", "D:approveRevision.NOT_ALLOWED"]
        );
        assert_eq!(
            said("N:frame:workspace->account, N:desktop/settings; N:a-b->c."),
            ["N:frame:workspace->account", "N:desktop/settings", "N:a-b->c"]
        );
        // one line break, and only the first of a list
        assert_eq!(said("F(a.b)\n`one`, `two`"), ["F(a.b) `one`"]);
        assert_eq!(said("F(a.b)  `one`"), ["F(a.b)"]);
        // nothing in a longer word, and no form without a name
        assert_eq!(
            said("CSRF_TOKEN:x ${D:-x} x.D:y çD:y -N:z F(<flow>) D:\\dir N:frame:<frame> N:desktop/${page}"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn lines_are_no_names() {
        assert_eq!(
            said("D:933, N:23-40 and F(repo.publish):96"),
            ["line D:933", "line N:23-40", "line F(repo.publish):96"]
        );
        assert_eq!(said("D:5xx"), Vec::<String>::new());
    }

    #[test]
    fn an_argument_is_one_citation_whole() {
        let is = |t: &str| argument(t).map(|c| c.text());
        assert_eq!(is("F(a.b) `x/Y`").as_deref(), Some("F(a.b) `x/Y`"));
        assert_eq!(is("F(a.b) x").as_deref(), Some("F(a.b) `x`"));
        assert_eq!(is("F(a.b)").as_deref(), Some("F(a.b)"));
        assert_eq!(is("D:connectRepo.LIST_EXPIRED").as_deref(), Some("D:connectRepo.LIST_EXPIRED"));
        for not in ["", "x", "D:", "D:a b", "D:933", "F(a.b) x y", "F(a.b):3", "N:a->", "G:x"] {
            assert_eq!(is(not), None, "{not}");
        }
    }
}
