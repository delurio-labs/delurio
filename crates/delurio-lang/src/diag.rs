//! Findings on ranges, with their tier and their age (the desktop editor's plan, §4.3 and §5.1; F(lsp.serve)
//! `serving`'s diagnostics: "each finding placed on its range, with its rule, its tier (T0, T1, T2) and, for T1 and T2,
//! its age").
//!
//! The checker gives a finding's place, a line and a column, and no end: until SPEC §10 gives findings an end (a
//! format change that waits for its word), a range ends where the token at its place ends, as the YAML tree says:
//! the key, the scalar, the alias or the flow collection (`[…]`, `{…}`) that starts there or holds it, cut at the
//! place's line, so a folded `say:` or a long list is never underlined whole. Where no token holds the place (a
//! comment, a line's end, a text that is no YAML) the range is the word at the place, and empty where there is none.
//!
//! A finding is kept with the text its check read: its range is in that text, and its age is that snapshot's
//! (`Age`). When the text changes after it, the finding is older than the text: `stale` says so, and `bytes_in` moves
//! its range through every change since, so it stays on its token while the person types and is never shown as fresh.

use std::ops::Range as Span;
use std::sync::Arc;
use std::time::Instant;

use delurio_core::check::CheckResult;
use delurio_core::yaml;

use crate::pos::{Encoding, LineIndex, Place, Range};
use crate::workspace::{Snapshot, key};

/// which check gave a finding (the plan's §5.1)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// what a file says of itself, on every key, in the engine's own thread (`t0`)
    T0,
    /// the whole check of the unit being edited, on a pause in typing, in a child process
    T1,
    /// the whole folder, on save, in a child process
    T2,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::T0 => "T0",
            Tier::T1 => "T1",
            Tier::T2 => "T2",
        }
    }
}

/// the moment a finding was found at: the snapshot its check read (the workspace's generation then) and the time
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Age {
    pub generation: u64,
    pub at: Instant,
}

impl Age {
    /// a check that reads this snapshot, now
    pub fn of(snap: &Snapshot) -> Age {
        Age { generation: snap.generation(), at: Instant::now() }
    }
}

/// a finding placed on its range in the text its check read
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// as the check gave it; its `file` absolute and normal
    pub finding: CheckResult,
    pub tier: Tier,
    pub age: Age,
    /// its range in bytes of that text: from its place to the end of the token there (`span`)
    pub bytes: Span<usize>,
}

impl Diagnostic {
    /// the finding placed in `text`, its file's text as its check read it; `tokens` are that text's, None to place it
    /// by the word at its place
    pub fn new(
        mut finding: CheckResult,
        tier: Tier,
        age: Age,
        text: &str,
        lines: &LineIndex,
        tokens: Option<&Tokens>,
    ) -> Diagnostic {
        finding.file = key(&finding.file);
        let bytes = span(text, lines, Place::new(finding.line, finding.column), tokens);
        Diagnostic { finding, tier, age, bytes }
    }

    /// the finding placed in its file's text in `snap`, the snapshot its check read: the tokens read from that text
    /// (the text parsed once; a caller that holds them, as T0 does, gives them to `new`)
    pub fn in_snapshot(finding: CheckResult, tier: Tier, age: Age, snap: &Snapshot) -> Diagnostic {
        let path = key(&finding.file);
        let Some(text) = snap.text(&path) else {
            return Diagnostic::new(finding, tier, age, "", &LineIndex::new(""), None);
        };
        let tokens = Tokens::of_file(&path, &text);
        match snap.document(&path) {
            Some(doc) => Diagnostic::new(finding, tier, age, &text, &doc.lines, tokens.as_ref()),
            None => Diagnostic::new(finding, tier, age, &text, &LineIndex::new(&text), tokens.as_ref()),
        }
    }

    pub fn path(&self) -> &str {
        &self.finding.file
    }

    /// whether the text its check read is older than the snapshot's: for T0, its file's text changed since (a T0
    /// finding is of one file); for T1 and T2, any file's did (`stale_within` narrows T1 to its unit's files)
    pub fn stale(&self, snap: &Snapshot) -> bool {
        match self.tier {
            Tier::T0 => snap.changed_since(self.age.generation, self.path()),
            Tier::T1 | Tier::T2 => snap.any_changed_since(self.age.generation),
        }
    }

    /// whether one of `files` changed since its check read them (a T1 finding, given its unit's files)
    pub fn stale_within<'a>(&self, snap: &Snapshot, files: impl IntoIterator<Item = &'a str>) -> bool {
        files.into_iter().any(|f| snap.changed_since(self.age.generation, f))
    }

    /// its byte range in its file's text in `snap`, moved through every change since its check read it; None when
    /// the changes cannot be followed that far (`Snapshot::moved`)
    pub fn bytes_in(&self, snap: &Snapshot) -> Option<Span<usize>> {
        snap.moved(self.path(), self.age.generation, self.bytes.clone())
    }

    /// its LSP range in its file's text in `snap`: moved through the changes since; where they cannot be followed,
    /// its place found again in the text as it is, on the word there
    pub fn range_in(&self, snap: &Snapshot, enc: Encoding) -> Range {
        let path = self.path();
        let text = snap.text(path).unwrap_or_else(|| Arc::from(""));
        let owned;
        let lines = match snap.document(path) {
            Some(doc) if Arc::ptr_eq(&doc.text, &text) => &doc.lines,
            _ => {
                owned = LineIndex::new(&text);
                &owned
            }
        };
        let bytes = self
            .bytes_in(snap)
            .unwrap_or_else(|| span(&text, lines, Place::new(self.finding.line, self.finding.column), None));
        lines.range(&text, bytes, enc)
    }
}

/// the byte range of a place in a text: from the place to the end of the token there (`Tokens::end_at`), never past
/// the place's line and without the blanks at that line's end; with no token there, the word at the place (up to a
/// blank), empty where the place is at a blank or the line's end
pub fn span(text: &str, lines: &LineIndex, place: Place, tokens: Option<&Tokens>) -> Span<usize> {
    let start = lines.place_offset(text, place);
    let rest = &text[start..];
    let line_end = start + rest.find(['\n', '\r']).unwrap_or(rest.len());
    let line_start = text[..start].rfind(['\n', '\r']).map_or(0, |i| i + 1);
    let token = tokens.and_then(|t| t.end_at(start, line_start)).map(|end| {
        let end = end.min(line_end);
        start + text[start..end].trim_end_matches([' ', '\t']).len()
    });
    let end = match token {
        Some(end) if end > start => end,
        _ => start + text[start..line_end].find([' ', '\t']).unwrap_or(line_end - start),
    };
    start..end
}

/// where the YAML tree's tokens are in a text, in bytes: each key's and scalar's value, each alias, and each flow
/// collection (`[…]`, `{…}`) whole. A block map or list is none: it starts at its first key or item, which is one.
/// Plain data: kept between runs and sent across threads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    /// sorted by start, and of one start the longer first (a flow collection before what it holds)
    spans: Vec<(usize, usize)>,
}

impl Tokens {
    /// the tokens of a text read as YAML, as `delurio check` reads a graph file (a catalog's JSON is YAML too). A text
    /// that is no YAML, or holds what delurio does not read (SPEC §1), has none: its findings are where it is so, and
    /// are placed by the word there, as T0 places them without reading the text whole
    pub fn of(text: &str) -> Tokens {
        let parsed = yaml::parse_document(text);
        if !parsed.doc.errors.is_empty() || yaml::unsupported(text).is_some() {
            return Tokens::default();
        }
        Tokens::of_document(text, &parsed.doc)
    }

    /// the tokens of a file the checker reads as YAML (`.yaml`, `.yml`, `.json`); None for any other
    pub fn of_file(path: &str, text: &str) -> Option<Tokens> {
        let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        matches!(ext.as_deref(), Some("yaml" | "yml" | "json")).then(|| Tokens::of(text))
    }

    /// the tokens of a document parsed from `text`
    pub fn of_document(text: &str, doc: &yaml::Document) -> Tokens {
        let mut units: Vec<(usize, usize)> = Vec::new();
        if let Some(node) = &doc.contents {
            walk(node, &mut units);
        }
        // the tree's offsets count UTF-16 units: in bytes, in one pass over the text
        if !text.is_ascii() {
            let mut at: Vec<usize> = units.iter().flat_map(|&(s, e)| [s, e]).collect();
            at.sort_unstable();
            at.dedup();
            let bytes = bytes_of_units(text, &at);
            let of = |u: usize| bytes[at.partition_point(|&x| x < u)];
            for span in &mut units {
                *span = (of(span.0), of(span.1));
            }
        }
        units.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        Tokens { spans: units }
    }

    /// the tokens moved `by` bytes on (a part's, placed where the part is in its file)
    pub fn moved(&self, by: usize) -> Tokens {
        Tokens { spans: self.spans.iter().map(|&(s, e)| (s + by, e + by)).collect() }
    }

    pub fn len(&self) -> usize {
        self.spans.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// where the token at `offset` ends: the innermost one that starts at or before it and holds it, of the tokens
    /// that start at or after `from` (its line's start: a token from an earlier line is not looked for); None when
    /// none holds it
    pub fn end_at(&self, offset: usize, from: usize) -> Option<usize> {
        let after = self.spans.partition_point(|&(s, _)| s <= offset);
        self.spans[..after].iter().rev().take_while(|&&(s, _)| s >= from).find(|&&(_, e)| e > offset).map(|&(_, e)| e)
    }
}

/// every token of a node and the nodes it holds, in UTF-16 units
fn walk(node: &yaml::Node, out: &mut Vec<(usize, usize)>) {
    let [start, end, _] = node.range();
    match node {
        yaml::Node::Scalar(_) | yaml::Node::Alias(_) => {
            if end > start {
                out.push((start, end));
            }
        }
        yaml::Node::Map(m) => {
            if m.flow && end > start {
                out.push((start, end));
            }
            for pair in &m.items {
                pair.key.iter().chain(&pair.value).for_each(|n| walk(n, out));
            }
        }
        yaml::Node::Seq(s) => {
            if s.flow && end > start {
                out.push((start, end));
            }
            s.items.iter().for_each(|n| walk(n, out));
        }
    }
}

/// the byte offset of each of `units` (UTF-16 offsets, sorted): past the text's end, its end
fn bytes_of_units(text: &str, units: &[usize]) -> Vec<usize> {
    let mut out = Vec::with_capacity(units.len());
    let mut wanted = units.iter().peekable();
    let mut seen = 0;
    for (i, c) in text.char_indices() {
        while let Some(&&u) = wanted.peek() {
            if u > seen {
                break;
            }
            out.push(i);
            wanted.next();
        }
        seen += c.len_utf16();
    }
    out.resize(units.len(), text.len());
    out
}
