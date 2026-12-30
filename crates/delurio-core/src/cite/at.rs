//! Which parts of a graph the lines of one of its files are in: the way back from a place to the clause that is written
//! there (`clause::places` goes the other way). A changed line of a graph is told so, and an editor's caret.
//!
//! A part here is one that steps follow from (`clause::steps`): of a flow a step, a guard, an assertion, a variable or
//! an effect; of its screens a node, and of their catalog a message, which is of the nodes that say it; of its needs a
//! need; of a domain an action, an entity or an invariant. A binding names the steps, events and nodes of its flow by
//! the keys it writes under them. A line of anything else, a title or a policy, is in none, and so is a line on which
//! two parts are written: which of them it means is not known.

use std::ops::RangeInclusive;
use std::sync::LazyLock;

use regex::Regex;

use super::graphs::{Graphs, Named};
use super::{Cited, Space};
use crate::nodepath::dirname;
use crate::schemas::{SchemaKind, schema_kind_of};
use crate::yaml::{Node, ParsedDocument, parse_document, read_yaml};

/// a part, and the lines of the file it is written on, 1-based
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// as a citation names it, with the key it is written under (`guards/mayDecide`); in a domain by its name alone
    pub name: String,
    pub lines: RangeInclusive<usize>,
}

/// the maps and lists of a graph file whose members are parts
fn sections(kind: SchemaKind) -> &'static [&'static str] {
    match kind {
        SchemaKind::Flow => &["states", "guards", "assertions", "context", "effects", "failures"],
        SchemaKind::Ui => &["nodes"],
        SchemaKind::Needs => &["needs"],
        SchemaKind::Binding => &["states", "events", "nodes"],
        SchemaKind::Domain => &["actions", "entities", "invariants"],
        _ => &[],
    }
}

/// from the line of a key, or of a list's item, to the last line its value is written on
fn lines_of(parsed: &ParsedDocument, start: usize, end: usize) -> RangeInclusive<usize> {
    let (first, end) = (parsed.line_pos(start).line, parsed.line_pos(end));
    // a block's end is the start of the line after it
    first..=if end.column == 1 && end.line > first { end.line - 1 } else { end.line }
}

/// every part a graph file of this kind writes, in its order; none of a text that is not YAML
pub fn written(kind: SchemaKind, text: &str) -> Vec<Written> {
    if kind == SchemaKind::Catalog {
        return messages(text);
    }
    let parsed = parse_document(text);
    let Some(top) = parsed.doc.contents.as_ref().and_then(Node::as_map) else { return Vec::new() };
    let mut out = Vec::new();
    for section in sections(kind) {
        let Some(node) = top.items.iter().find(|p| p.key_string() == *section).and_then(|p| p.value.as_ref()) else {
            continue;
        };
        let named = |name: &str| match (kind, *section) {
            (SchemaKind::Domain, _) => name.to_string(),
            // what a step does when its action fails is written under the step's name
            (_, "failures") => format!("states/{name}"),
            (_, section) => format!("{section}/{name}"),
        };
        match node {
            Node::Map(map) => {
                for pair in &map.items {
                    let Some(key) = &pair.key else { continue };
                    let [start, end, _] = key.range();
                    let end = pair.value.as_ref().map_or(end, |v| v.range()[1]);
                    out.push(Written { name: named(&pair.key_string()), lines: lines_of(&parsed, start, end) });
                }
            }
            Node::Seq(seq) => {
                for item in &seq.items {
                    let id = item.as_map().and_then(|m| m.items.iter().find(|p| p.key_string() == "id"));
                    let Some(id) = id.and_then(|p| p.value.as_ref()?.as_scalar()?.value.as_str()) else { continue };
                    let [start, end, _] = item.range();
                    out.push(Written { name: named(id), lines: lines_of(&parsed, start, end) });
                }
            }
            _ => {}
        }
    }
    out
}

/// a catalog's messages, each a line `"<key>": "<message>"`
fn messages(text: &str) -> Vec<Written> {
    static KEY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"^\s*("(?:[^"\\]|\\.)*")\s*:"#).expect("the pattern compiles"));
    let key = |line: &str| crate::js::json_parse(KEY.captures(line)?.get(1)?.as_str()).ok()?.as_str().map(String::from);
    let named = text.lines().enumerate().filter_map(|(i, line)| Some((i + 1, key(line)?)));
    named.map(|(line, name)| Written { name, lines: line..=line }).collect()
}

/// the line a changed line speaks of: a comment, or an empty line, is written for what follows it
fn meant(lines: &[&str], line: usize) -> usize {
    let is_said = |l: &&str| !l.trim_start().is_empty() && !l.trim_start().starts_with('#');
    let below = lines.get(line.saturating_sub(1)..).unwrap_or_default();
    below.iter().position(is_said).map_or(line, |i| line + i)
}

/// the parts that `lines` of the file are in, each once, in the file's order
pub fn parts_at(kind: SchemaKind, text: &str, lines: RangeInclusive<usize>) -> Vec<Written> {
    let parts = written(kind, text);
    let all: Vec<&str> = text.lines().collect();
    let (first, last) = (*lines.start(), (*lines.end()).min(all.len()));
    let mut out: Vec<Written> = Vec::new();
    for line in first..=last {
        let own = parts.iter().filter(|p| p.lines.contains(&line)).collect::<Vec<_>>();
        // a comment above a part is outside it, or at the end of the one before
        let is_comment = all[line - 1].trim_start().starts_with('#');
        let there = if own.is_empty() || is_comment {
            let line = meant(&all, line);
            let below: Vec<&Written> = parts.iter().filter(|p| p.lines.contains(&line)).collect();
            if below.is_empty() { own } else { below }
        } else {
            own
        };
        if let [one] = there.as_slice()
            && !out.contains(one)
        {
            out.push((*one).clone());
        }
    }
    out
}

impl Graphs {
    /// What the parts of a graph file are in these graphs, by the names `parts_at` gives them; a name the graphs do not
    /// have is left out. `file` is absolute, and `text` is what it holds.
    pub fn parts_named(&self, file: &str, text: &str, names: &[String]) -> Vec<Named> {
        let Some(kind) = schema_kind_of(file) else { return Vec::new() };
        let (space, graph) = match kind {
            SchemaKind::Domain => match read_yaml(text).ok().and_then(|v| v.get_str("id").map(str::to_string)) {
                Some(id) => (Space::Domain, id),
                None => return Vec::new(),
            },
            // a base binding names no flow, and many extend it
            SchemaKind::Binding => match read_yaml(text).ok().and_then(|v| v.get_str("flow").map(str::to_string)) {
                Some(id) => (Space::Flow, id),
                None => return Vec::new(),
            },
            SchemaKind::Catalog => match self.flow_in(&dirname(&dirname(file))) {
                Some(id) => (Space::Flow, id.to_string()),
                None => return Vec::new(),
            },
            _ => match self.flow_in(&dirname(file)) {
                Some(id) => (Space::Flow, id.to_string()),
                None => return Vec::new(),
            },
        };
        let find = |name: String| self.find(&Cited { space, graph: Some(graph.clone()), name: Some(name) }).ok()?;
        if kind == SchemaKind::Catalog {
            let nodes = self.nodes_saying(&graph, names);
            return nodes.into_iter().filter_map(|n| find(format!("nodes/{n}"))).collect();
        }
        names.iter().cloned().filter_map(find).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOW: &str = "\
id: shop.pay
title: Pay
guards:
  # who may
  mayPay: \"a and b\"
  other: x
failures:
  paying: { refused: [NO] }
states:
  cart:
    on:
      PAY: paying

  # sends it
  paying:
    invoke: { action: pay }
  done: { type: final }
assertions:
  - id: never-twice
    never: \"state == 'paying'\"
";

    fn names(kind: SchemaKind, text: &str, lines: RangeInclusive<usize>) -> Vec<String> {
        parts_at(kind, text, lines).into_iter().map(|w| w.name).collect()
    }

    #[test]
    fn a_line_of_a_flow_is_in_its_part() {
        let at = |line: usize| names(SchemaKind::Flow, FLOW, line..=line);
        assert_eq!(at(12), ["states/cart"]);
        assert_eq!(at(16), ["states/paying"]);
        assert_eq!(at(17), ["states/done"]);
        assert_eq!(at(20), ["assertions/never-twice"]);
        // written under the step's name, elsewhere
        assert_eq!(at(8), ["states/paying"]);
        // a title is no part, nor a section's own key
        assert_eq!(at(2), Vec::<String>::new());
        assert_eq!(at(9), Vec::<String>::new());
    }

    #[test]
    fn a_comment_speaks_of_what_follows_it() {
        assert_eq!(names(SchemaKind::Flow, FLOW, 4..=4), ["guards/mayPay"]);
        assert_eq!(names(SchemaKind::Flow, FLOW, 14..=14), ["states/paying"]);
    }

    #[test]
    fn lines_over_several_parts_are_in_each() {
        assert_eq!(names(SchemaKind::Flow, FLOW, 5..=6), ["guards/mayPay", "guards/other"]);
        // `paying` is written in two places, and is there twice
        assert_eq!(names(SchemaKind::Flow, FLOW, 1..=99).len(), 7);
    }

    #[test]
    fn two_parts_on_one_line_are_not_told_apart() {
        let text = "guards: { a: x, b: y }\n";
        assert_eq!(names(SchemaKind::Flow, text, 1..=1), Vec::<String>::new());
    }

    #[test]
    fn the_other_files_have_theirs() {
        let ui = "nodes:\n  page: { role: main }\n  pay:\n    role: button\n";
        assert_eq!(names(SchemaKind::Ui, ui, 4..=4), ["nodes/pay"]);
        let needs = "needs:\n  - id: told\n    need: x\n";
        assert_eq!(names(SchemaKind::Needs, needs, 3..=3), ["needs/told"]);
        let domain = "actions:\n  pay:\n    refusals:\n      NO: {}\npolicies:\n  - { do: [pay] }\n";
        assert_eq!(names(SchemaKind::Domain, domain, 4..=4), ["pay"]);
        assert_eq!(names(SchemaKind::Domain, domain, 6..=6), Vec::<String>::new());
        let catalog = "{\n  \"pay.now\": \"Pay\",\n  \"no\": \"No\"\n}\n";
        assert_eq!(names(SchemaKind::Catalog, catalog, 2..=2), ["pay.now"]);
        // a text that is no YAML yet, as an edit may leave it
        assert_eq!(names(SchemaKind::Flow, "states: [\n  a: {\n", 1..=2), Vec::<String>::new());
    }
}
