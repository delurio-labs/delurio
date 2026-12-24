//! Places in a text. The language server counts a line's characters in UTF-16 code units, the editor's own positions in
//! Unicode characters and its text in bytes: `ş` is one, one and two of them, `日` one, one and three, `😀` two, one and
//! four.

use std::ops::Range;

use gpui_kit::{base::input::RopeExt as _, component::input::Rope};
use lsp_types::Position;

/// The byte at a position the server gave. One past the end of its line, or of the text, is that end.
pub(crate) fn byte_at(text: &Rope, place: Position) -> usize {
    let row = place.line as usize;
    if row >= text.lines_len() {
        return text.len();
    }
    let start = text.line_start_offset(row);
    let end = start + text.line_len(row);
    let at = text.offset_to_offset_utf16(start) + place.character as usize;
    text.offset_utf16_to_offset(at.min(text.offset_to_offset_utf16(end)))
}

/// The bytes of a range the server gave.
pub(crate) fn bytes_of(text: &Rope, range: lsp_types::Range) -> Range<usize> {
    let start = byte_at(text, range.start);
    start..byte_at(text, range.end).max(start)
}

/// The range, or the character beside it when it is empty: a mark on nothing is not seen.
pub(crate) fn visible(text: &Rope, bytes: Range<usize>) -> Range<usize> {
    if !bytes.is_empty() {
        return bytes;
    }
    let at = bytes.start;
    let row = text.offset_to_point(at).row;
    let start = text.line_start_offset(row);
    let end = start + text.line_len(row);
    let character = text.offset_to_char_index(at);
    if at < end {
        at..text.char_index_to_offset(character + 1)
    } else if at > start {
        text.char_index_to_offset(character - 1)..at
    } else {
        bytes
    }
}

/// The position of a byte, as the server counts it.
pub(crate) fn place_of(text: &Rope, byte: usize) -> Position {
    let row = text.offset_to_point(byte).row;
    let column = text.offset_to_offset_utf16(byte) - text.offset_to_offset_utf16(text.line_start_offset(row));
    Position::new(count(row), count(column))
}

/// The line a byte is on, without its end.
pub(crate) fn line_at(text: &Rope, byte: usize) -> String {
    let start = text.line_start_offset(text.offset_to_point(byte).row);
    let end = start + text.line_len(text.offset_to_point(byte).row);
    text.slice(start..end).to_string()
}

/// The same range as the editor counts it.
pub(crate) fn for_editor(text: &Rope, bytes: &Range<usize>) -> lsp_types::Range {
    lsp_types::Range::new(text.offset_to_position(bytes.start), text.offset_to_position(bytes.end))
}

/// A line or a column. LSP has no greater one than this.
fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The one change that makes `old` into `new`: the bytes of `old` it writes over, and those of `new` that stand there.
/// Where nothing changed, both are empty.
pub(crate) fn change(old: &Rope, new: &Rope) -> (Range<usize>, Range<usize>) {
    let is_between = |old_at: usize, new_at: usize| old.is_char_boundary(old_at) && new.is_char_boundary(new_at);
    let mut start = alike(old.chunks(), new.chunks(), false);
    while !is_between(start, start) {
        start -= 1;
    }
    let (old_end, new_end) = (old.chunks_at(old.len()).0.reversed(), new.chunks_at(new.len()).0.reversed());
    let mut tail = alike(old_end, new_end, true).min(old.len().min(new.len()) - start);
    while !is_between(old.len() - tail, new.len() - tail) {
        tail -= 1;
    }
    (start..old.len() - tail, start..new.len() - tail)
}

/// How many bytes two texts have in common from one of their ends, each text given in chunks from there. A text shares
/// with the one it was edited from every chunk nothing was written in, and those are not read.
fn alike<'a>(old: impl Iterator<Item = &'a str>, new: impl Iterator<Item = &'a str>, from_end: bool) -> usize {
    let (mut old, mut new) = (old.map(str::as_bytes), new.map(str::as_bytes));
    let (mut here, mut there): (&[u8], &[u8]) = (&[], &[]);
    let mut same = 0;
    loop {
        if here.is_empty() {
            let Some(chunk) = old.next() else { return same };
            here = chunk;
        }
        if there.is_empty() {
            let Some(chunk) = new.next() else { return same };
            there = chunk;
        }
        let most = here.len().min(there.len());
        let is_shared = std::ptr::eq(here, there);
        let alike = if is_shared {
            most
        } else if from_end {
            here.iter().rev().zip(there.iter().rev()).take_while(|(a, b)| a == b).count()
        } else {
            here.iter().zip(there).take_while(|(a, b)| a == b).count()
        };
        same += alike;
        if alike < most {
            return same;
        }
        (here, there) = if from_end {
            (&here[..here.len() - most], &there[..there.len() - most])
        } else {
            (&here[most..], &there[most..])
        };
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{base::input::RopeExt as _, component::input::Rope};
    use lsp_types::Position;

    use super::{byte_at, change, for_editor, place_of};

    #[test]
    fn a_place_is_the_same_character_however_it_is_counted() {
        let text = Rope::from("ad: ğşıİ x\n日本語: 😀 y\n");
        for (what, line, utf16, characters) in [('x', 0, 9, 9), ('語', 1, 2, 2), ('😀', 1, 5, 5), ('y', 1, 8, 7)] {
            let byte = text.to_string().find(what).expect("it is in the text");
            assert_eq!(byte_at(&text, Position::new(line, utf16)), byte, "{what}");
            assert_eq!(place_of(&text, byte), Position::new(line, utf16), "{what}");
            assert_eq!(for_editor(&text, &(byte..byte)).start, Position::new(line, characters), "{what}");
        }
    }

    #[test]
    fn a_place_past_an_end_is_that_end() {
        let text = Rope::from("aş\nb");
        assert_eq!(byte_at(&text, Position::new(0, 9)), 3);
        assert_eq!(byte_at(&text, Position::new(1, 9)), 5);
        assert_eq!(byte_at(&text, Position::new(9, 0)), 5);
    }

    #[test]
    fn a_change_is_as_small_as_it_can_be_and_splits_no_character() {
        for (old, new, bytes, text) in [
            ("abc", "abxc", 2..2, "x"),
            ("abc", "ac", 1..2, ""),
            ("aa", "aaa", 2..2, "a"),
            ("", "ş", 0..0, "ş"),
            // ş and ğ share their second byte's neighbours, not their first
            ("aşb", "ağb", 1..3, "ğ"),
            // 日 and 旦 begin with the same byte
            ("日本", "旦本", 0..3, "旦"),
            ("same", "same", 4..4, ""),
        ] {
            let (before, after) = change(&Rope::from(old), &Rope::from(new));
            assert_eq!((before, &new[after]), (bytes.clone(), text), "{old} to {new}");
            assert_eq!(format!("{}{text}{}", &old[..bytes.start], &old[bytes.end..]), new);
        }
    }

    #[test]
    fn a_change_in_a_long_text_is_found_wherever_it_is() {
        let old = Rope::from("- ad: ğşıİ 日本語 😀\n".repeat(5000));
        for row in [0, 1, 2499, 4999, 5000] {
            for (length, words) in [(0, "x"), (3, ""), (0, "\n"), (6, "yeni")] {
                let mut new = old.clone();
                let start = old.line_start_offset(row);
                let end = (start + length).min(old.len());
                new.remove(start..end);
                new.insert(start, words);
                let (before, after) = change(&old, &new);
                let made = [old.slice(..before.start).to_string(), new.slice(after).to_string()].concat();
                assert!(new == made + &old.slice(before.end..).to_string(), "row {row}, {words:?}");
                assert!(before.len() <= length, "row {row}, {words:?}: {before:?}");
            }
        }
    }
}
