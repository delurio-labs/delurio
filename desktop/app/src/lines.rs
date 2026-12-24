//! An open file's text in the accessibility tree: a run a line, the whole file, on screen or not. gpui-kit's editor
//! names a line's run by the line's number and makes every run again on every frame, so there a new line at the top
//! is a change to each line under it. Here a line keeps its runs and their ids for as long as it is in the text, and
//! an edit makes again only the lines it touched.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use gpui_kit::{
    A11ySubtreeBuilder,
    accesskit::{Node, NodeId, Role, TextDirection, TextPosition, TextSelection},
    base::input::RopeExt as _,
    component::input::Rope,
};
use similar::{Algorithm, DiffOp};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::places;

/// A run gives its characters' lengths, and the places of its words, as bytes: it holds no more characters than this,
/// and no longer one.
const MOST: usize = u8::MAX as usize;

/// How long an edit of many places is looked at for the lines it left alone. After that, more of them are made again.
const PATIENCE: Duration = Duration::from_millis(5);

/// The lines of a text, as they were when it was last followed.
pub(crate) struct Lines {
    text: Rope,
    all: Vec<Line>,
    /// The id of the next line that comes in.
    next: u64,
}

struct Line {
    id: u64,
    /// One, or more for a line of over [`MOST`] characters.
    runs: Vec<Node>,
}

impl Default for Lines {
    fn default() -> Self {
        Self { text: Rope::from(""), all: vec![Line { id: 0, runs: runs_of("") }], next: 1 }
    }
}

impl Lines {
    /// Takes the text as it is now.
    pub(crate) fn follow(&mut self, now: &Rope) {
        let (old, new) = places::change(&self.text, now);
        if old.is_empty() && new.is_empty() {
            return;
        }
        let old_rows = rows(&self.text, &old);
        let (old, new) = (lines_in(&self.text, &old_rows), lines_in(now, &rows(now, &new)));

        // a line typed in before another leaves that one as it is, though its first bytes are what differs
        let top = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
        let (old, new) = (&old[top..], &new[top..]);
        let bottom = old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old == new).count();
        let (old, new) = (&old[..old.len() - bottom], &new[..new.len() - bottom]);

        let first = old_rows.start + top;
        let mut left = self.all.splice(first..first + old.len(), []).map(Some).collect::<Vec<_>>();
        let mut next = self.next;
        let mut lines = Vec::with_capacity(new.len());
        let ops = similar::capture_diff_slices_deadline(Algorithm::Myers, old, new, Some(Instant::now() + PATIENCE));
        for op in ops {
            let (was, is) = (op.old_range(), op.new_range());
            let is_same = matches!(op, DiffOp::Equal { .. });
            for (at, row) in is.enumerate() {
                // a line written over is the same line, as far as there was one for it
                let was = was.clone().nth(at).and_then(|was| left[was].take());
                lines.push(match was {
                    Some(line) if is_same => line,
                    Some(line) => Line { id: line.id, runs: runs_of(&new[row]) },
                    None => {
                        next += 1;
                        Line { id: next - 1, runs: runs_of(&new[row]) }
                    }
                });
            }
        }
        self.next = next;
        self.all.splice(first..first, lines);
        self.text = now.clone();
        debug_assert_eq!(self.all.len(), now.lines_len());
    }

    /// Puts the runs under the node of the text, and on it the selection: the byte it began at, and the caret's.
    pub(crate) fn push(&self, (anchor, focus): (usize, usize), builder: &mut A11ySubtreeBuilder<'_>) {
        for (id, node) in self.nodes(|line, run| builder.synthetic_node_id(("line", line, run))).collect::<Vec<_>>() {
            builder.push_child(id, node);
        }
        let place = |byte| {
            let (line, run, character_index) = self.place(byte);
            TextPosition { node: builder.synthetic_node_id(("line", line, run)), character_index }
        };
        let selection = TextSelection { anchor: place(anchor), focus: place(focus) };
        builder.parent_node().set_text_selection(selection);
    }

    /// Every run, from the top, by the id it has as this run of this line.
    fn nodes(&self, id: impl Fn(u64, usize) -> NodeId) -> impl Iterator<Item = (NodeId, Node)> {
        self.all.iter().flat_map(move |line| {
            let ids: Vec<_> = (0..line.runs.len()).map(|run| id(line.id, run)).collect();
            let with_links = |(run, node): (usize, &Node)| {
                let mut node = node.clone();
                if let Some(before) = run.checked_sub(1) {
                    node.set_previous_on_line(ids[before]);
                }
                if let Some(after) = ids.get(run + 1) {
                    node.set_next_on_line(*after);
                }
                (ids[run], node)
            };
            line.runs.iter().enumerate().map(with_links).collect::<Vec<_>>()
        })
    }

    /// The line and the run a byte of the text is in, and how many of the run's characters begin before it.
    fn place(&self, byte: usize) -> (u64, usize, usize) {
        let place = self.text.offset_to_point(byte);
        let line = &self.all[place.row];
        let mut left = place.column;
        for (run, node) in line.runs.iter().enumerate() {
            for (character, length) in node.character_lengths().iter().enumerate() {
                if left == 0 {
                    return (line.id, run, character);
                }
                left = left.saturating_sub(usize::from(*length));
            }
        }
        let last = line.runs.len() - 1;
        (line.id, last, line.runs[last].character_lengths().len())
    }
}

/// The rows a range of bytes is on.
fn rows(text: &Rope, bytes: &Range<usize>) -> Range<usize> {
    text.offset_to_point(bytes.start).row..text.offset_to_point(bytes.end).row + 1
}

/// The lines on these rows, each with its end. A text that ends a line has one more, empty.
fn lines_in(text: &Rope, rows: &Range<usize>) -> Vec<String> {
    let bytes = text.line_start_offset(rows.start)..text.line_start_offset(rows.end);
    let mut lines: Vec<_> = text.slice(bytes).to_string().split_inclusive('\n').map(str::to_owned).collect();
    // the last row of a text that ends a line
    lines.resize(rows.len(), String::new());
    lines
}

/// The runs of one line, given with its end. A character is a grapheme cluster, as the editor moves its caret.
fn runs_of(line: &str) -> Vec<Node> {
    let mut characters: Vec<(&str, bool)> = Vec::new();
    let mut is_after_space = true;
    for cluster in line.graphemes(true) {
        let is_space = cluster.chars().all(char::is_whitespace);
        let mut starts_word = is_after_space && !is_space;
        is_after_space = is_space;
        let mut rest = cluster;
        while !rest.is_empty() {
            // no run can hold a longer cluster whole, and one left out would be missing from the text
            let (character, after) = rest.split_at(rest.floor_char_boundary(MOST));
            characters.push((character, std::mem::take(&mut starts_word)));
            rest = after;
        }
    }
    let run = |characters: &[(&str, bool)]| {
        let mut node = Node::new(Role::TextRun);
        node.set_text_direction(TextDirection::LeftToRight);
        node.set_value(characters.iter().map(|(character, _)| *character).collect::<String>());
        node.set_character_lengths(characters.iter().map(|(character, _)| byte(character.len())).collect::<Vec<_>>());
        let starts = characters.iter().enumerate().filter(|(_, (_, starts_word))| *starts_word);
        node.set_word_starts(starts.map(|(at, _)| byte(at)).collect::<Vec<_>>());
        node
    };
    if characters.is_empty() {
        // the caret needs a run to be in
        return vec![run(&[])];
    }
    characters.chunks(MOST).map(run).collect()
}

/// A length or a place in a run, which holds no more than [`MOST`].
fn byte(n: usize) -> u8 {
    u8::try_from(n).expect("a run holds 255 characters, each of 255 bytes, at most")
}

#[cfg(test)]
mod tests {
    use std::{
        collections::{HashMap, HashSet},
        hash::{DefaultHasher, Hash as _, Hasher as _},
    };

    use gpui_kit::{
        accesskit::{Node, NodeId},
        base::input::RopeExt as _,
        component::input::Rope,
    };
    use proptest::{prelude::*, sample::Index, test_runner::RngSeed};

    use super::Lines;

    fn followed(text: &Rope) -> Lines {
        let mut lines = Lines::default();
        lines.follow(text);
        lines
    }

    /// The runs, from the top, as the tree has them.
    fn nodes(lines: &Lines) -> Vec<(NodeId, Node)> {
        let id = |line: u64, run: usize| {
            let mut hasher = DefaultHasher::new();
            (line, run).hash(&mut hasher);
            NodeId(hasher.finish())
        };
        lines.nodes(id).collect()
    }

    fn joined(lines: &Lines) -> String {
        nodes(lines).iter().filter_map(|(_, node)| node.value()).collect()
    }

    /// How many runs came in, went or changed.
    fn differing(before: &[(NodeId, Node)], after: &[(NodeId, Node)]) -> usize {
        let (before, after): (HashMap<_, _>, HashMap<_, _>) =
            (before.iter().cloned().collect(), after.iter().cloned().collect());
        let gone = before.keys().filter(|id| !after.contains_key(id)).count();
        gone + after.iter().filter(|(id, node)| before.get(id) != Some(node)).count()
    }

    fn file_of(lines: usize) -> String {
        (0..lines).fold(String::new(), |text, n| text + &format!("  - id: state{n} # ğşıİ 日本語 😀\n"))
    }

    /// The text that the runs up to a place hold.
    fn before(lines: &Lines, byte: usize) -> String {
        let (id, run, character) = lines.place(byte);
        let mut text = String::new();
        for line in &lines.all {
            for (at, node) in line.runs.iter().enumerate() {
                let value = node.value().expect("a run has its text");
                if (line.id, at) == (id, run) {
                    let bytes: usize = node.character_lengths()[..character].iter().map(|n| usize::from(*n)).sum();
                    return text + &value[..bytes];
                }
                text.push_str(value);
            }
        }
        panic!("there is no run {run} of a line {id}")
    }

    #[test]
    fn a_line_put_in_changes_no_other() {
        for (what, at, words, most) in [
            ("before a line", 0, "new\n", 1),
            ("a line broken in two", 9, "\n", 2),
            ("at a line's end", 43, "\n", 1),
            ("a letter", 9, "x", 1),
        ] {
            let mut text = Rope::from(file_of(3000));
            let mut lines = followed(&text);
            let at = text.line_start_offset(1500) + at;
            let was = nodes(&lines);
            text.insert(at, words);
            lines.follow(&text);
            assert!(differing(&was, &nodes(&lines)) <= most, "{what}: {}", differing(&was, &nodes(&lines)));
            assert_eq!(joined(&lines), text.to_string(), "{what}");
        }
    }

    #[test]
    fn a_line_keeps_its_id_when_others_come_and_go() {
        let id_of = |lines: &Lines, words: &str| {
            let (id, _) = nodes(lines).into_iter().find(|(_, node)| node.value() == Some(words)).expect("it is there");
            id
        };
        let mut lines = followed(&Rope::from("a\nb\nkept\nc\nd\n"));
        let id = id_of(&lines, "kept\n");
        // edited in two places at once, on both sides of it
        for text in ["a\nnew\nb\nkept\nc!\nd\n", "kept\nd\n", "x\ny\nz\nkept\n"] {
            lines.follow(&Rope::from(text));
            assert_eq!(id_of(&lines, "kept\n"), id, "{text:?}");
        }
        lines.follow(&Rope::from("x\ny\nz\nkept on\n"));
        assert_eq!(id_of(&lines, "kept on\n"), id, "written in, it is the same line");
    }

    #[test]
    fn a_line_longer_than_a_run_is_linked_and_whole() {
        let long = format!("{}\n", "aş ".repeat(200));
        let all = nodes(&followed(&Rope::from(format!("{long}b"))));
        let [first, second, third, last] = all.as_slice() else { panic!("{} runs", all.len()) };
        assert_eq!(first.1.next_on_line(), Some(second.0));
        assert_eq!(second.1.previous_on_line(), Some(first.0));
        assert_eq!(third.1.previous_on_line(), Some(second.0));
        assert_eq!((third.1.next_on_line(), last.1.previous_on_line()), (None, None));
    }

    #[test]
    fn a_character_too_long_for_a_run_is_there_in_parts() {
        let text = format!("a{}\r\nb", "\u{301}".repeat(400));
        let lines = followed(&Rope::from(text.as_str()));
        assert_eq!(joined(&lines), text);
        assert_eq!(before(&lines, text.len()), text);
    }

    #[test]
    fn words_begin_after_spaces() {
        let all = nodes(&followed(&Rope::from("  to: ödeme # x\n")));
        assert_eq!(all[0].1.word_starts(), [2, 6, 12, 14]);
    }

    #[test]
    fn a_file_of_two_megabytes_is_there_whole() {
        let text = file_of(50_000);
        assert!(text.len() > 2 * 1024 * 1024);
        assert_eq!(joined(&followed(&Rope::from(text.as_str()))), text);
    }

    /// What one edit writes over: where from, how many characters, and with what.
    fn edits() -> impl Strategy<Value = Vec<(Index, usize, String)>> {
        let words = prop_oneof![
            4 => "[a-zğşıİ :#-]{1,6}",
            3 => Just("\n".to_owned()),
            2 => Just(String::new()),
            1 => Just("\r\n".to_owned()),
            1 => Just("- id: a\n  to: b\n\n- id: a\n".to_owned()),
            1 => "[日本語😀\u{301}\u{200d}\r]{1,4}",
            1 => "[x ]{250,520}",
        ];
        let over = prop_oneof![5 => Just(0_usize), 3 => 1..4_usize, 1 => 4..200_usize];
        prop::collection::vec((any::<Index>(), over, words), 1000)
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 4, rng_seed: RngSeed::Fixed(87), max_shrink_iters: 200, ..ProptestConfig::default()
        })]

        #[test]
        fn after_a_thousand_edits_the_runs_are_the_file(edits in edits()) {
            let mut text = Rope::from(file_of(40));
            let mut lines = followed(&text);
            for (n, (at, over, words)) in edits.into_iter().enumerate() {
                let start = text.char_index_to_offset(at.index(text.offset_to_char_index(text.len()) + 1));
                let end = text.char_index_to_offset(text.offset_to_char_index(start) + over).min(text.len());
                text.remove(start..end);
                text.insert(start, &words);
                lines.follow(&text);

                let whole = text.to_string();
                prop_assert_eq!(&joined(&lines), &whole);
                let ids: HashSet<_> = lines.all.iter().map(|line| line.id).collect();
                prop_assert_eq!(ids.len(), lines.all.len(), "two lines have one id");
                // the runs are the ones the text makes when it is read anew
                if n % 16 == 0 || n == 999 {
                    let runs = |lines: &Lines| lines.all.iter().map(|line| line.runs.clone()).collect::<Vec<_>>();
                    prop_assert!(runs(&lines) == runs(&followed(&text)));
                }
                // the caret is where it is in the file; inside a character it is at that one's end
                let caret = start + words.len();
                let there = before(&lines, caret);
                prop_assert!(whole.starts_with(&there) && there.len() >= caret, "{} for {caret}", there.len());
            }
        }
    }
}
