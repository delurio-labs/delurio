//! What a side panel lists: a file of the folder, a finding, a name of the file in front, or a place that names
//! something. Every row is in the accessibility tree, on screen or not
//! (F(desktop.local.edit) `whole-content-in-the-tree`).

use std::cmp::Ordering;

use gpui_kit::{SharedString, component::input::Rope};
use lsp_types::{Range, SymbolKind};
use serde::Deserialize;

use crate::{history::Edit, language::Found, places, tongue, words::words};

/// A row, and the place it goes to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    /// What it says, drawn and read out alike.
    pub(crate) words: SharedString,
    /// What it is about, which stays when its words say another age or another line.
    pub(crate) about: SharedString,
    pub(crate) path: SharedString,
    /// The place, as the language server counts it.
    pub(crate) range: Range,
    /// How far inside other rows it is.
    pub(crate) depth: usize,
    /// The language its words are in.
    pub(crate) tongue: SharedString,
    /// Its place in a tree, when the rows are one.
    pub(crate) branch: Option<Branch>,
}

/// A folder or a file in the tree of the folder's files.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Branch {
    /// Its own name, drawn in place of the row's words.
    pub(crate) name: SharedString,
    /// What is drawn after it.
    pub(crate) marks: SharedString,
    /// Whether what is in it is shown, when it is a folder.
    pub(crate) is_open: Option<bool>,
    /// Its place among those in the same folder, counted from 0 as AccessKit does, and how many they are.
    pub(crate) position: usize,
    pub(crate) size: usize,
}

impl Row {
    /// Whether what is in it is shown, when it is a folder.
    pub(crate) fn is_open(&self) -> Option<bool> {
        self.branch.as_ref()?.is_open
    }
}

/// A place as `delurio check` writes one: its line and its column, from 1.
pub(crate) fn place(path: &str, range: Range) -> String {
    format!("{path} {}:{}", range.start.line + 1, range.start.character + 1)
}

/// The rows of what was found in a file.
pub(crate) fn of_found(path: &str, found: &[Found], now: std::time::SystemTime) -> Vec<Row> {
    let row = |found: &Found| Row {
        words: found.words_at(&place(path, found.range), now).into(),
        about: found.about().into(),
        path: path.to_owned().into(),
        range: found.range,
        depth: 0,
        tongue: tongue::CHECKER,
        branch: None,
    };
    found.iter().map(row).collect()
}

/// A name of a file's outline, as the server gives it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Symbol {
    name: String,
    /// In the graphs' own words. A release before 0.29.0 has none, only LSP's number for it.
    #[serde(rename = "delurioKind")]
    own_kind: Option<String>,
    kind: SymbolKind,
    range: Range,
    selection_range: Range,
    #[serde(default)]
    children: Vec<Symbol>,
}

/// What a name is, by the number LSP has for it. It has one for some that the graphs tell apart.
fn in_words(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::CLASS => "state",
        SymbolKind::EVENT => "event",
        SymbolKind::METHOD => "effect",
        SymbolKind::FUNCTION => "guard or action",
        SymbolKind::OBJECT => "node",
        SymbolKind::STRING => "catalog key",
        SymbolKind::STRUCT => "entity",
        SymbolKind::CONSTANT => "invariant",
        SymbolKind::FILE => "page",
        SymbolKind::PACKAGE => "frame",
        SymbolKind::VARIABLE => "variable",
        _ => "name",
    }
}

/// The rows of a file's outline, each name before those inside it.
pub(crate) fn of_names(path: &SharedString, tongue: &SharedString, names: Vec<Symbol>) -> Vec<Row> {
    fn add(names: Vec<Symbol>, depth: usize, path: &SharedString, tongue: &SharedString, rows: &mut Vec<Row>) {
        for Symbol { name, own_kind, kind, range, selection_range, children } in names {
            let kind = own_kind.as_deref().unwrap_or_else(|| in_words(kind));
            // the kind is the graphs' own word, and a catalog that has none for it says that one
            let said = words!("Outline.kind", kind = kind.replace(' ', "_"), words = kind);
            let (first, last) = (range.start.line + 1, range.end.line + 1);
            rows.push(Row {
                words: words!("Outline.item", name = name, kind = said, first = first, last = last),
                about: format!("{kind} {name}").into(),
                path: path.clone(),
                range: selection_range,
                depth,
                tongue: tongue.clone(),
                branch: None,
            });
            add(children, depth + 1, path, tongue, rows);
        }
    }
    let mut rows = Vec::new();
    add(names, 0, path, tongue, &mut rows);
    rows
}

/// The row of a place that names something, with its line of the text.
pub(crate) fn of_reference(path: &SharedString, text: &Rope, range: Range) -> Row {
    let start = places::byte_at(text, range.start);
    let line = places::line_at(text, start);
    Row {
        words: format!("{}: {}", place(path, range), line.trim()).into(),
        about: SharedString::default(),
        path: path.clone(),
        range,
        depth: 0,
        tongue: tongue::of_file(path, &text.to_string()),
        branch: None,
    }
}

/// The same places after an edit of a file. Those in another file are as they were.
pub(crate) fn follow(rows: &[Row], edit: &Edit) -> Vec<Row> {
    let follow = |row: &Row| {
        if row.path != edit.path {
            return row.clone();
        }
        let bytes = edit.moved(&places::bytes_of(&edit.before, row.range));
        let range = Range::new(places::place_of(&edit.after, bytes.start), places::place_of(&edit.after, bytes.end));
        of_reference(&row.path, &edit.after, range)
    };
    rows.iter().map(follow).collect()
}

/// The order of a file's places among the others': by the file, then from its top.
pub(crate) fn order(a: &Row, b: &Row) -> Ordering {
    (&a.path, a.range.start, a.range.end).cmp(&(&b.path, b.range.start, b.range.end))
}

/// The place among the new rows of the one the keyboard was on: the same one, or else what is where it was.
pub(crate) fn stay(old: &[Row], at: usize, new: &[Row]) -> usize {
    let same = old.get(at).and_then(|was| {
        let is_same = |(_, row): &(usize, &Row)| row.path == was.path && row.about == was.about;
        let far = |row: &Row| row.range.start.line.abs_diff(was.range.start.line);
        new.iter().enumerate().filter(is_same).min_by_key(|(_, row)| far(row)).map(|(at, _)| at)
    });
    same.unwrap_or_else(|| at.min(new.len().saturating_sub(1)))
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::Rope;
    use lsp_types::{Position, Range};

    use super::{Row, follow, of_reference, stay};
    use crate::history::Edit;

    fn row(about: &'static str, line: u32) -> Row {
        let at = Position::new(line, 0);
        Row {
            words: about.into(),
            about: about.into(),
            path: "a".into(),
            range: Range::new(at, at),
            depth: 0,
            tongue: "en".into(),
            branch: None,
        }
    }

    #[test]
    fn the_keyboard_stays_on_what_it_was_on() {
        let old = [row("x", 0), row("y", 3), row("x", 9)];
        for (what, at, new, there) in [
            ("one more before it", 1, vec![row("z", 0), row("x", 1), row("y", 4)], 2),
            ("the nearer of two alike", 2, vec![row("x", 0), row("x", 8)], 1),
            ("it is gone", 1, vec![row("x", 0), row("x", 9)], 1),
            ("the last is gone", 2, vec![row("y", 3)], 0),
            ("none is left", 2, vec![], 0),
        ] {
            assert_eq!(stay(&old, at, &new), there, "{what}");
        }
    }

    #[test]
    fn a_reference_follows_the_edits_before_it() {
        let text = Rope::from("日本語: ş\n  hedef: ödendi 😀\n");
        let range = Range::new(Position::new(1, 9), Position::new(1, 15));
        let rows = [of_reference(&"a".into(), &text, range)];
        assert_eq!(rows[0].words, "a 2:10: hedef: ödendi 😀");
        // `ş` into two lines, and the name itself into another
        let edit = Edit::writing("a".into(), text.clone(), &[11..13, 23..30], "bitti");
        assert_eq!(edit.after.to_string(), "日本語: bitti\n  hedef: bitti 😀\n");
        let moved = follow(&rows, &edit);
        assert_eq!((moved[0].words.as_ref(), moved[0].range.end), ("a 2:10: hedef: bitti 😀", Position::new(1, 14)));
        let other = Edit::between("b".into(), text, Rope::from(""));
        assert_eq!(follow(&rows, &other), rows);
    }
}
