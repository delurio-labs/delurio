//! One history of the edits in a window's files, as F(desktop.local.edit) `UNDO` says: undo takes back the last step,
//! in whichever files it was made. The editor keeps a history of its own for each file, which knows nothing of the
//! others and is reached only while its file is on screen, so it is passed by.

use std::ops::Range;

use gpui_kit::{SharedString, component::input::Rope};

use crate::places;

/// How many steps are kept.
const KEPT: usize = 1000;

/// The bytes of a text, and those that stand there after the edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Patch {
    pub(crate) before: Range<usize>,
    pub(crate) after: Range<usize>,
}

/// What a step made of one file.
#[derive(Clone)]
pub(crate) struct Edit {
    pub(crate) path: SharedString,
    pub(crate) before: Rope,
    pub(crate) after: Rope,
    /// What differs, from the top.
    pub(crate) patches: Vec<Patch>,
}

impl Edit {
    /// The edit that writes `to` in each of these places, which are in order and apart.
    pub(crate) fn writing(path: SharedString, before: Rope, places: &[Range<usize>], to: &str) -> Self {
        let old = before.to_string();
        let (mut new, mut done, mut patches) = (String::with_capacity(old.len()), 0, Vec::with_capacity(places.len()));
        for place in places {
            new.push_str(&old[done..place.start]);
            let start = new.len();
            new.push_str(to);
            patches.push(Patch { before: place.clone(), after: start..new.len() });
            done = place.end;
        }
        new.push_str(&old[done..]);
        Self { path, before, after: Rope::from(new), patches }
    }

    /// The edit that made one text of the other.
    pub(crate) fn between(path: SharedString, before: Rope, after: Rope) -> Self {
        let (old, new) = (before.to_string(), after.to_string());
        let (bytes, words) = places::change(&old, &new);
        let changed = Patch { after: bytes.start..bytes.start + words.len(), before: bytes };
        Self { path, before, after, patches: vec![changed] }
    }

    fn reversed(&self) -> Self {
        let patches =
            self.patches.iter().map(|Patch { before, after }| Patch { before: after.clone(), after: before.clone() });
        Self {
            path: self.path.clone(),
            before: self.after.clone(),
            after: self.before.clone(),
            patches: patches.collect(),
        }
    }

    /// Where the bytes of the text before are in the text after. What was written over is all of what replaced it.
    pub(crate) fn moved(&self, bytes: &Range<usize>) -> Range<usize> {
        let start = self.moved_byte(bytes.start, |patch| patch.after.start);
        start..self.moved_byte(bytes.end, |patch| patch.after.end).max(start)
    }

    fn moved_byte(&self, at: usize, within: impl Fn(&Patch) -> usize) -> usize {
        match self.patches.iter().rev().find(|patch| patch.before.start < at || patch.before == (at..at)) {
            Some(patch) if at < patch.before.end => within(patch),
            Some(patch) => patch.after.end + (at - patch.before.end),
            None => at,
        }
    }
}

/// What one undo takes back.
#[derive(Clone)]
pub(crate) struct Step {
    /// One for each file.
    pub(crate) edits: Vec<Edit>,
    /// What it was, when it was more than typing.
    pub(crate) name: Option<SharedString>,
}

impl Step {
    pub(crate) fn reversed(&self) -> Self {
        Self { edits: self.edits.iter().map(Edit::reversed).collect(), name: self.name.clone() }
    }
}

/// How the last step can go on: typing is one step, and so is deleting, for as long as each key goes on from the last.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Goes {
    /// Characters come in, the next one at this byte.
    In(usize),
    /// Characters go, the next one before or at this byte.
    Out(usize),
    /// An input method writes a word, until it is done.
    Composing,
}

#[derive(Default)]
pub(crate) struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
    goes: Option<Goes>,
    /// Whether a step waits for a file to be read.
    pub(crate) is_waiting: bool,
}

impl History {
    /// Takes note of what the person did to a file's text.
    pub(crate) fn typed(&mut self, edit: Edit, is_composing: bool) {
        let Patch { before: old, after: new } = edit.patches[0].clone();
        let is_word = |text: &Rope, bytes: &Range<usize>| !text.slice(bytes.clone()).to_string().contains(['\n', '\r']);
        let goes_on = match self.goes {
            Some(Goes::Composing) => true,
            Some(Goes::In(at)) => old == (at..at) && is_word(&edit.after, &new),
            Some(Goes::Out(at)) => new.is_empty() && (old.start == at || old.end == at) && is_word(&edit.before, &old),
            None => false,
        };
        self.undone.clear();
        self.goes = if is_composing {
            Some(Goes::Composing)
        } else if old.is_empty() && is_word(&edit.after, &new) || self.goes == Some(Goes::Composing) {
            Some(Goes::In(new.end))
        } else if new.is_empty() && is_word(&edit.before, &old) {
            Some(Goes::Out(new.start))
        } else {
            None
        };
        if goes_on
            && let Some(Step { edits, name: None }) = self.done.last_mut()
            && let [last] = edits.as_mut_slice()
            && last.path == edit.path
        {
            *last = Edit::between(edit.path, last.before.clone(), edit.after);
            return;
        }
        self.keep(Step { edits: vec![edit], name: None });
    }

    /// Takes note of a step that was made.
    pub(crate) fn made(&mut self, step: Step) {
        self.undone.clear();
        self.goes = None;
        self.keep(step);
    }

    fn keep(&mut self, step: Step) {
        if self.done.len() == KEPT {
            self.done.remove(0);
        }
        self.done.push(step);
    }

    /// The step to take back. It is out of the history until [`Self::was_undone`].
    pub(crate) fn undo(&mut self) -> Option<Step> {
        self.goes = None;
        self.done.pop()
    }

    pub(crate) fn was_undone(&mut self, step: Step) {
        self.undone.push(step);
    }

    /// The step to make again. It is out of the history until [`Self::was_redone`].
    pub(crate) fn redo(&mut self) -> Option<Step> {
        self.goes = None;
        self.undone.pop()
    }

    pub(crate) fn was_redone(&mut self, step: Step) {
        self.keep(step);
    }

    /// Lets go of what was done in this file alone: it was closed, or read again from the disk.
    pub(crate) fn forget(&mut self, path: &str) {
        self.goes = None;
        let is_other = |step: &Step| step.edits.iter().any(|edit| edit.path != path);
        self.done.retain(is_other);
        self.undone.retain(is_other);
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::Rope;

    use super::{Edit, History, Patch};

    /// What is left at each undo, after the text went through all of these.
    fn undone(texts: &[&str], is_composing: bool) -> Vec<String> {
        let mut history = History::default();
        for pair in texts.windows(2) {
            history.typed(Edit::between("a".into(), Rope::from(pair[0]), Rope::from(pair[1])), is_composing);
        }
        std::iter::from_fn(|| history.undo()).map(|step| step.edits[0].before.to_string()).collect()
    }

    #[test]
    fn a_word_typed_is_one_step_and_so_is_a_word_deleted() {
        for (what, texts, left) in [
            ("a word", &["", "ş", "şı", "şı "][..], &[""][..]),
            ("a line ended", &["", "a", "a\n", "a\nb"], &["a\n", "a", ""]),
            ("typing elsewhere", &["xy", "axy", "axyb"], &["axy", "xy"]),
            ("backspace", &["日本語", "日本", "日"], &["日本語"]),
            ("delete", &["xabc", "xbc", "xc"], &["xabc"]),
            ("typing, then deleting", &["", "a", "ab", "a"], &["ab", ""]),
            ("a word written over", &["abc", "x", "xy"], &["x", "abc"]),
        ] {
            assert_eq!(undone(texts, false), left, "{what}");
        }
    }

    #[test]
    fn a_word_an_input_method_composes_is_one_step() {
        assert_eq!(undone(&["", "に", "にほ", "日本", "日本語"], true), [""]);
    }

    #[test]
    fn a_step_in_several_files_outlives_one_that_is_closed() {
        let edit = |path: &'static str| Edit::between(path.into(), Rope::from("ad"), Rope::from("isim"));
        let mut history = History::default();
        history.typed(Edit::between("a".into(), Rope::from(""), Rope::from("ad")), false);
        history.made(super::Step { edits: vec![edit("a"), edit("b")], name: Some("the rename".into()) });
        history.forget("a");
        assert_eq!(history.undo().expect("the rename is there").edits.len(), 2);
        assert!(history.undo().is_none());
    }

    #[test]
    fn a_name_written_in_every_place_moves_the_rest_and_goes_back() {
        let edit = Edit::writing("a".into(), Rope::from("ş: 日, ş: x"), &[0..2, 9..11], "yeni");
        assert_eq!(edit.after.to_string(), "yeni: 日, yeni: x");
        assert_eq!(edit.patches[1], Patch { before: 9..11, after: 11..15 });
        for (before, after) in [(0..2, 0..4), (4..7, 6..9), (9..11, 11..15), (13..14, 17..18), (10..10, 11..15)] {
            assert_eq!(edit.moved(&before), after, "{before:?}");
        }
        assert_eq!(edit.reversed().moved(&(11..15)), 9..11);
        assert_eq!(edit.reversed().after.to_string(), "ş: 日, ş: x");
    }
}
