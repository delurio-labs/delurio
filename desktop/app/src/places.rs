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

/// The one change that makes `old` into `new`: the bytes of `old` it takes the place of, and its text.
pub(crate) fn change<'a>(old: &str, new: &'a str) -> (Range<usize>, &'a str) {
    let same = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let start = (0..=same).rev().find(|at| old.is_char_boundary(*at) && new.is_char_boundary(*at)).unwrap_or(0);
    let (old_rest, new_rest) = (&old[start..], &new[start..]);
    let same = old_rest.bytes().rev().zip(new_rest.bytes().rev()).take_while(|(a, b)| a == b).count();
    let is_boundary = |tail: &usize| {
        old_rest.is_char_boundary(old_rest.len() - tail) && new_rest.is_char_boundary(new_rest.len() - tail)
    };
    let tail = (0..=same).rev().find(is_boundary).unwrap_or(0);
    (start..old.len() - tail, &new_rest[..new_rest.len() - tail])
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::Rope;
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
            assert_eq!(change(old, new), (bytes.clone(), text), "{old} to {new}");
            assert_eq!(format!("{}{text}{}", &old[..bytes.start], &old[bytes.end..]), new);
        }
    }
}
