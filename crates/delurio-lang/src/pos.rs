//! Positions, converted at this one place (the desktop editor's plan, §4.3). Four ways to say where a character is:
//!
//! - **delurio-core's place**: a 1-based line and a 1-based column, the column counted in UTF-16 code units, as
//!   JavaScript counts them (`At`, a `CheckResult`'s `line` and `column`). A line ends at `\n` only, as the YAML
//!   reader's line counter ends it: a `\r` before it is the line's last unit.
//! - **a byte offset** into the UTF-8 text: what a Rust string and an editor's rope index by.
//! - **a UTF-16 offset**: what delurio-core's YAML reader gives as a node's range.
//! - **an LSP position**: a 0-based line and a 0-based character, counted in the encoding the client and the server
//!   agreed on at `initialize` (`positionEncoding`, LSP 3.17): UTF-16 by default, UTF-8 or UTF-32 when both say so. A
//!   line ends at `\n`, `\r\n` or `\r`, and the line break is not in the line.
//!
//! They part where a character is not ASCII (ğ is 2 bytes and 1 UTF-16 unit, 日 3 bytes and 1 unit, 😀 4 bytes and 2
//! units) and where a line ends with `\r\n` or `\r`. `LineIndex` is built once per text and answers each conversion
//! without walking the text before the line.

/// how an LSP position counts the characters of a line (`PositionEncodingKind`)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Encoding {
    /// bytes of UTF-8 (`utf-8`)
    Utf8,
    /// UTF-16 code units (`utf-16`), LSP's default and the one every client supports
    #[default]
    Utf16,
    /// Unicode scalar values (`utf-32`)
    Utf32,
}

impl Encoding {
    /// LSP's name for it
    pub fn as_str(self) -> &'static str {
        match self {
            Encoding::Utf8 => "utf-8",
            Encoding::Utf16 => "utf-16",
            Encoding::Utf32 => "utf-32",
        }
    }

    /// the encoding of LSP's name; None for one this server does not speak
    pub fn from_name(name: &str) -> Option<Encoding> {
        match name {
            "utf-8" => Some(Encoding::Utf8),
            "utf-16" => Some(Encoding::Utf16),
            "utf-32" => Some(Encoding::Utf32),
            _ => None,
        }
    }

    /// the one to speak, from the client's list in its order of preference (`general.positionEncodings`): its
    /// first that this server speaks, else UTF-16, which LSP says every server speaks
    pub fn negotiate<'a>(offered: impl IntoIterator<Item = &'a str>) -> Encoding {
        offered.into_iter().find_map(Encoding::from_name).unwrap_or_default()
    }

    fn width(self, c: char) -> usize {
        match self {
            Encoding::Utf8 => c.len_utf8(),
            Encoding::Utf16 => c.len_utf16(),
            Encoding::Utf32 => 1,
        }
    }
}

/// an LSP position: 0-based line, 0-based character in the agreed encoding
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

impl Position {
    pub fn new(line: u32, character: u32) -> Position {
        Position { line, character }
    }
}

/// an LSP range: from `start` up to, not including, `end`
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

impl Range {
    pub fn new(start: Position, end: Position) -> Range {
        Range { start, end }
    }
}

/// delurio-core's place: 1-based line, 1-based column in UTF-16 code units, a line ending at `\n`
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    pub line: usize,
    pub column: usize,
}

impl Place {
    pub fn new(line: usize, column: usize) -> Place {
        Place { line, column }
    }
}

impl From<delurio_core::error::At> for Place {
    fn from(at: delurio_core::error::At) -> Place {
        Place { line: at.line, column: at.column }
    }
}

/// where the lines of one text start, both as LSP ends a line and as delurio-core does, and which lines are ASCII
/// (where every count is the byte count)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineIndex {
    len: usize,
    /// the byte offset of each LSP line's start; the first is 0
    lsp: Vec<usize>,
    /// the byte offset where each LSP line's text ends, before its line break
    lsp_end: Vec<usize>,
    /// the byte offset of each of delurio-core's lines' start (after each `\n`); the first is 0
    core: Vec<usize>,
    /// whether each of delurio-core's lines is ASCII, its `\n` included
    core_ascii: Vec<bool>,
}

impl LineIndex {
    pub fn new(text: &str) -> LineIndex {
        let bytes = text.as_bytes();
        let mut lsp = vec![0];
        let mut lsp_end = Vec::new();
        let mut core = vec![0];
        let mut core_ascii = Vec::new();
        let mut ascii = true;
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b >= 0x80 {
                ascii = false;
            }
            match b {
                b'\n' => {
                    lsp_end.push(i);
                    lsp.push(i + 1);
                    core.push(i + 1);
                    core_ascii.push(ascii);
                    ascii = true;
                }
                b'\r' => {
                    lsp_end.push(i);
                    if bytes.get(i + 1) == Some(&b'\n') {
                        i += 1;
                        core.push(i + 1);
                        core_ascii.push(ascii);
                        ascii = true;
                    }
                    lsp.push(i + 1);
                }
                _ => {}
            }
            i += 1;
        }
        lsp_end.push(bytes.len());
        core_ascii.push(ascii);
        LineIndex { len: bytes.len(), lsp, lsp_end, core, core_ascii }
    }

    /// the index after a change of its text: the bytes `old` of the text before are now `old.start..new_end` of `text`.
    /// Only the lines the change touches are read; those after it move
    pub(crate) fn change(&mut self, text: &str, old: std::ops::Range<usize>, new_end: usize) {
        // from the start of the line the change starts in to the end of the one it ends in, both beside a `\n`, which
        // ends a line of LSP's and of delurio-core's alike, whatever `\r` is near
        let first = self.core.partition_point(|&s| s <= old.start) - 1;
        let from = self.core[first];
        let to = text.as_bytes()[new_end..].iter().position(|&b| b == b'\n').map(|i| new_end + i + 1);
        let mut read = LineIndex::new(&text[from..to.unwrap_or(text.len())]);
        if to.is_some() {
            // what follows the last `\n` read is the first line kept
            read.lsp.pop();
            read.lsp_end.pop();
            read.core.pop();
            read.core_ascii.pop();
        }
        let kept = |starts: &[usize]| match to {
            Some(to) => starts.partition_point(|&s| s < to - new_end + old.end),
            None => starts.len(),
        };
        let core = first..kept(&self.core);
        let lsp = self.lsp.partition_point(|&s| s < from)..kept(&self.lsp);
        let put = |all: &mut Vec<usize>, lines: std::ops::Range<usize>, read: Vec<usize>| {
            let after = lines.start + read.len();
            all.splice(lines, read.into_iter().map(|at| at + from));
            for at in &mut all[after..] {
                *at = *at - old.end + new_end;
            }
        };
        put(&mut self.core, core.clone(), read.core);
        put(&mut self.lsp, lsp.clone(), read.lsp);
        put(&mut self.lsp_end, lsp, read.lsp_end);
        self.core_ascii.splice(core, read.core_ascii);
        self.len = text.len();
    }

    /// the text's length in bytes
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// how many lines LSP counts (an empty text, and a text ending with a line break, have one more, empty)
    pub fn lines(&self) -> usize {
        self.lsp.len()
    }

    /// the byte range of an LSP line's text, its line break left out; None past the last line
    pub fn line_range(&self, line: u32) -> Option<std::ops::Range<usize>> {
        let l = line as usize;
        Some(*self.lsp.get(l)?..self.lsp_end[l])
    }

    /// the LSP position of a byte offset. An offset inside a character, or past the text's end, is taken as the
    /// character's start or the text's end; one inside a `\r\n` as the line's end.
    pub fn position(&self, text: &str, offset: usize, enc: Encoding) -> Position {
        let offset = floor_char(text, offset.min(self.len));
        let line = self.lsp.partition_point(|&s| s <= offset) - 1;
        let start = self.lsp[line];
        let end = offset.min(self.lsp_end[line]);
        let character = count(&text[start..end], enc);
        Position { line: line as u32, character: character as u32 }
    }

    /// the byte offset of an LSP position. As LSP says, a character past the line's end is the line's end, and a
    /// line past the last is the text's end; a character inside a character (half of a surrogate pair, a byte inside
    /// a UTF-8 sequence) is that character's start.
    pub fn offset(&self, text: &str, pos: Position, enc: Encoding) -> usize {
        let Some(range) = self.line_range(pos.line) else { return self.len };
        let line = &text[range.clone()];
        range.start + byte_of(line, pos.character as usize, enc)
    }

    /// the LSP range of a byte range
    pub fn range(&self, text: &str, bytes: std::ops::Range<usize>, enc: Encoding) -> Range {
        Range { start: self.position(text, bytes.start, enc), end: self.position(text, bytes.end, enc) }
    }

    /// the byte range of an LSP range
    pub fn bytes(&self, text: &str, range: Range, enc: Encoding) -> std::ops::Range<usize> {
        let start = self.offset(text, range.start, enc);
        start..self.offset(text, range.end, enc).max(start)
    }

    /// the byte offset of delurio-core's place. A column past its line's end (its `\n` included) is the line's end; a
    /// line past the last is the text's end; line 0 (the YAML reader's place before the first line) and column 0 are
    /// the first.
    pub fn place_offset(&self, text: &str, place: Place) -> usize {
        let line = place.line.max(1) - 1;
        let Some(&start) = self.core.get(line) else { return self.len };
        // the line's own text, up to its `\n`
        let end = self.core.get(line + 1).map_or(self.len, |next| next - 1);
        let column = place.column.max(1) - 1;
        if self.core_ascii[line] {
            return start + column.min(end - start);
        }
        start + byte_of(&text[start..end], column, Encoding::Utf16)
    }

    /// delurio-core's place of a byte offset
    pub fn place(&self, text: &str, offset: usize) -> Place {
        let offset = floor_char(text, offset.min(self.len));
        let line = self.core.partition_point(|&s| s <= offset) - 1;
        let start = self.core[line];
        let column = if self.core_ascii[line] { offset - start } else { count(&text[start..offset], Encoding::Utf16) };
        Place { line: line + 1, column: column + 1 }
    }

    /// the LSP position of delurio-core's place
    pub fn place_position(&self, text: &str, place: Place, enc: Encoding) -> Position {
        self.position(text, self.place_offset(text, place), enc)
    }

    /// delurio-core's place of an LSP position
    pub fn position_place(&self, text: &str, pos: Position, enc: Encoding) -> Place {
        self.place(text, self.offset(text, pos, enc))
    }

    /// the byte offset of a UTF-16 offset into the text (a YAML node's range); one past the end is the end
    pub fn utf16_offset(&self, text: &str, units: usize) -> usize {
        byte_of(text, units, Encoding::Utf16)
    }
}

/// how many units of `enc` the text is
pub fn count(text: &str, enc: Encoding) -> usize {
    match enc {
        Encoding::Utf8 => text.len(),
        _ if text.is_ascii() => text.len(),
        Encoding::Utf16 => text.chars().map(char::len_utf16).sum(),
        Encoding::Utf32 => text.chars().count(),
    }
}

/// the byte offset in `line` after `units` units of `enc`: its end when the line is shorter, and the start of the
/// character a unit falls inside
fn byte_of(line: &str, units: usize, enc: Encoding) -> usize {
    if enc == Encoding::Utf8 || line.is_ascii() {
        return floor_char(line, units.min(line.len()));
    }
    let mut seen = 0;
    for (i, c) in line.char_indices() {
        let w = enc.width(c);
        if seen + w > units {
            return i;
        }
        seen += w;
    }
    line.len()
}

/// the start of the character the byte offset falls inside
fn floor_char(text: &str, mut offset: usize) -> usize {
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// the text with the LSP range replaced by `with` (an editor's incremental change, `TextDocumentContentChangeEvent`)
pub fn apply_change(text: &str, range: Range, with: &str, enc: Encoding) -> String {
    let index = LineIndex::new(text);
    let bytes = index.bytes(text, range, enc);
    let mut out = String::with_capacity(text.len() - bytes.len() + with.len());
    out.push_str(&text[..bytes.start]);
    out.push_str(with);
    out.push_str(&text[bytes.end..]);
    out
}

#[cfg(test)]
mod tests {
    use super::LineIndex;

    /// every change of every text here, at every place and of every length, leaves the index the changed text has
    #[test]
    fn a_changed_index_is_the_changed_texts() {
        let texts = ["", "a", "\n", "\r\n", "ğ: ş\r\nb\r\r\n\n日本😀\nc", "a\r\nb\rc\n", "\n\r\n\r"];
        let typed = ["", "x", "ı", "\n", "\r", "\r\n", "\n\r", "ğ\n日\r\nz\n"];
        for before in texts {
            let places = || (0..=before.len()).filter(|&i| before.is_char_boundary(i));
            for start in places() {
                for end in places().filter(|&e| e >= start) {
                    for with in typed {
                        let mut after = before.to_string();
                        after.replace_range(start..end, with);
                        let mut index = LineIndex::new(before);
                        index.change(&after, start..end, start + with.len());
                        assert_eq!(index, LineIndex::new(&after), "{before:?} {start}..{end} {with:?}");
                    }
                }
            }
        }
    }
}
