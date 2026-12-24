//! An open file's text in the accessibility tree: a run a line, the whole file, on screen or not. gpui-kit's editor
//! names a line's run by the line's number and makes every run again on every frame, so there a new line at the top
//! is a change to each line under it. Here a line keeps its runs and their ids for as long as it is in the text, and
//! an edit makes again only the lines it touched.

use std::{
    ops::Range,
    sync::Arc,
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

/// An edit of no more lines than this, before and after, is looked at to the end for the lines it left alone. That takes
/// a few milliseconds at most, and on a busy machine a clock could run out before the first line.
const FEW: usize = 500;

/// How long an edit of more lines is looked at. After that, more of them are made again.
const PATIENCE: Duration = Duration::from_millis(5);

/// The lines of a text, as they were when it was last followed.
#[derive(Default)]
pub(crate) struct Lines {
    text: Rope,
    /// None until a text is first followed, and from then on one a line.
    all: Vec<Line>,
    /// The number of the next line that comes in.
    next: u64,
    /// An id of the node the runs are under: theirs are made of its.
    under: Option<NodeId>,
}

struct Line {
    /// Its number, which goes with it.
    number: u64,
    /// One, or more for a line of over [`MOST`] characters. They are shared with the tree, which takes a run it has
    /// already as no change without a look at its words.
    runs: Vec<(NodeId, Arc<Node>)>,
}

impl Lines {
    /// Takes the text as it is now. A run's id is made of its line's number and its place in the line.
    fn follow(&mut self, now: &Rope, id: impl Fn(u64, usize) -> NodeId) {
        let line = |number, words: &str| Line { number, runs: runs_of(words, |run| id(number, run)) };
        if self.all.is_empty() {
            let words = lines_in(now, &(0..now.lines_len()));
            self.all = (self.next..).zip(&words).map(|(number, words)| line(number, words)).collect();
            self.next += words.len() as u64;
            self.text = now.clone();
            return;
        }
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
        let deadline = (old.len() + new.len() > FEW).then(|| Instant::now() + PATIENCE);
        let ops = similar::capture_diff_slices_deadline(Algorithm::Myers, old, new, deadline);
        for op in ops {
            let (was, is) = (op.old_range(), op.new_range());
            let is_same = matches!(op, DiffOp::Equal { .. });
            for (at, row) in is.enumerate() {
                // a line written over is the same line, as far as there was one for it
                let was = was.clone().nth(at).and_then(|was| left[was].take());
                lines.push(match was {
                    Some(was) if is_same => was,
                    Some(was) => line(was.number, &new[row]),
                    None => {
                        next += 1;
                        line(next - 1, &new[row])
                    }
                });
            }
        }
        self.next = next;
        self.all.splice(first..first, lines);
        self.text = now.clone();
        debug_assert_eq!(self.all.len(), now.lines_len());
    }

    /// Takes the text as it is now and puts its runs under the node of it, and on that one the selection: the byte it
    /// began at, and the caret's.
    pub(crate) fn push(&mut self, now: &Rope, (anchor, focus): (usize, usize), builder: &mut A11ySubtreeBuilder<'_>) {
        let under = Some(builder.synthetic_node_id("text"));
        if self.under != under {
            *self = Self { under, ..Self::default() };
        }
        self.follow(now, |line, run| builder.synthetic_node_id(("line", line, run)));
        for (id, node) in self.all.iter().flat_map(|line| &line.runs) {
            builder.push_shared_child(*id, node.clone());
        }
        let selection = TextSelection { anchor: self.place(anchor), focus: self.place(focus) };
        builder.parent_node().set_text_selection(selection);
    }

    /// The byte of the text that a run begins at.
    pub(crate) fn start_of(&self, run: NodeId) -> Option<usize> {
        self.all.iter().enumerate().find_map(|(row, line)| {
            let at = line.runs.iter().position(|(id, _)| *id == run)?;
            let before = line.runs[..at].iter().filter_map(|(_, node)| node.value()).map(str::len).sum::<usize>();
            Some(self.text.line_start_offset(row) + before)
        })
    }

    /// The run a byte of the text is in, and how many of the run's characters begin before it.
    fn place(&self, byte: usize) -> TextPosition {
        let place = self.text.offset_to_point(byte);
        let runs = &self.all[place.row].runs;
        let mut left = place.column;
        for (id, node) in runs {
            for (character_index, length) in node.character_lengths().iter().enumerate() {
                if left == 0 {
                    return TextPosition { node: *id, character_index };
                }
                left = left.saturating_sub(usize::from(*length));
            }
        }
        let (id, node) = runs.last().expect("a line has a run");
        TextPosition { node: *id, character_index: node.character_lengths().len() }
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

/// The runs of one line, given with its end, each by its id and linked to the ones beside it. A character is a grapheme
/// cluster, as the editor moves its caret.
fn runs_of(line: &str, id: impl Fn(usize) -> NodeId) -> Vec<(NodeId, Arc<Node>)> {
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
    // the caret needs a run to be in, on an empty line too
    let count = characters.len().div_ceil(MOST).max(1);
    let run = |at: usize| {
        let characters = &characters[at * MOST..characters.len().min((at + 1) * MOST)];
        let mut node = Node::new(Role::TextRun);
        node.set_text_direction(TextDirection::LeftToRight);
        node.set_value(characters.iter().map(|(character, _)| *character).collect::<String>());
        node.set_character_lengths(characters.iter().map(|(character, _)| byte(character.len())).collect::<Vec<_>>());
        let starts = characters.iter().enumerate().filter(|(_, (_, starts_word))| *starts_word);
        node.set_word_starts(starts.map(|(at, _)| byte(at)).collect::<Vec<_>>());
        if at > 0 {
            node.set_previous_on_line(id(at - 1));
        }
        if at + 1 < count {
            node.set_next_on_line(id(at + 1));
        }
        (id(at), Arc::new(node))
    };
    (0..count).map(run).collect()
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
        sync::Arc,
    };

    use gpui_kit::{
        accesskit::{Node, NodeId},
        base::input::RopeExt as _,
        component::input::Rope,
    };
    use proptest::{prelude::*, sample::Index, test_runner::RngSeed};

    use super::Lines;

    fn id(line: u64, run: usize) -> NodeId {
        let mut hasher = DefaultHasher::new();
        (line, run).hash(&mut hasher);
        NodeId(hasher.finish())
    }

    fn followed(text: &Rope) -> Lines {
        let mut lines = Lines::default();
        lines.follow(text, id);
        lines
    }

    /// The runs, from the top, as the tree has them.
    fn nodes(lines: &Lines) -> Vec<(NodeId, Arc<Node>)> {
        lines.all.iter().flat_map(|line| line.runs.clone()).collect()
    }

    fn joined(lines: &Lines) -> String {
        nodes(lines).iter().filter_map(|(_, node)| node.value()).collect()
    }

    /// How many runs came in, went or were made again.
    fn differing(before: &[(NodeId, Arc<Node>)], after: &[(NodeId, Arc<Node>)]) -> usize {
        let (before, after): (HashMap<_, _>, HashMap<_, _>) =
            (before.iter().cloned().collect(), after.iter().cloned().collect());
        let gone = before.keys().filter(|id| !after.contains_key(id)).count();
        let is_kept = |id: &NodeId, node: &Arc<Node>| before.get(id).is_some_and(|was| Arc::ptr_eq(was, node));
        gone + after.iter().filter(|(id, node)| !is_kept(id, node)).count()
    }

    fn file_of(lines: usize) -> String {
        (0..lines).fold(String::new(), |text, n| text + &format!("  - id: state{n} # ğşıİ 日本語 😀\n"))
    }

    /// The text that the runs up to a place hold.
    fn before(lines: &Lines, byte: usize) -> String {
        let place = lines.place(byte);
        let mut text = String::new();
        for (id, node) in nodes(lines) {
            let value = node.value().expect("a run has its text");
            if id == place.node {
                let before = &node.character_lengths()[..place.character_index];
                return text + &value[..before.iter().map(|n| usize::from(*n)).sum()];
            }
            text.push_str(value);
        }
        panic!("there is no run {:?}", place.node)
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
            lines.follow(&text, id);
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
        let kept = id_of(&lines, "kept\n");
        // edited in two places at once, on both sides of it
        for text in ["a\nnew\nb\nkept\nc!\nd\n", "kept\nd\n", "x\ny\nz\nkept\n"] {
            lines.follow(&Rope::from(text), id);
            assert_eq!(id_of(&lines, "kept\n"), kept, "{text:?}");
        }
        lines.follow(&Rope::from("x\ny\nz\nkept on\n"), id);
        assert_eq!(id_of(&lines, "kept on\n"), kept, "written in, it is the same line");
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
    fn a_run_says_where_in_the_text_it_begins() {
        let mut lines = followed(&Rope::from("a\n"));
        lines.follow(&Rope::from(format!("öde\n\n{}\r\nb\n", "日本 ".repeat(200))), id);
        let mut at = 0;
        for (run, node) in nodes(&lines) {
            assert_eq!(lines.start_of(run), Some(at));
            at += node.value().expect("a run has its text").len();
        }
        assert_eq!(at, lines.text.len());
        assert_eq!(lines.start_of(id(99, 0)), None);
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
                lines.follow(&text, id);

                let whole = text.to_string();
                prop_assert_eq!(&joined(&lines), &whole);
                let ids: HashSet<_> = nodes(&lines).into_iter().map(|(id, _)| id).collect();
                prop_assert_eq!(ids.len(), nodes(&lines).len(), "two runs have one id");
                // the runs are the ones the text makes when it is read anew
                if n % 16 == 0 || n == 999 {
                    let words = |lines: &Lines| -> Vec<_> {
                        let of = |node: &Node| (node.value().map(str::to_owned), node.word_starts().to_vec());
                        nodes(lines).iter().map(|(_, node)| (of(node), node.character_lengths().to_vec())).collect()
                    };
                    prop_assert_eq!(words(&lines), words(&followed(&text)));
                }
                // the caret is where it is in the file; inside a character it is at that one's end
                let caret = start + words.len();
                let there = before(&lines, caret);
                prop_assert!(whole.starts_with(&there) && there.len() >= caret, "{} for {caret}", there.len());
            }
        }
    }
}
