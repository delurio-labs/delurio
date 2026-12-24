//! A file as it is on disk and as an editor shows it. The editor's text has no byte order mark and ends every line with
//! `\n`; [`File::with_text`] turns an edited text back into bytes, and keeps the file's own for all that was not edited.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

/// Why a file takes no edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadOnly {
    /// delurio's tools write it, and would write over an edit.
    Generated,
    /// It is outside the folder: a link, or its own path, leads out.
    Outside,
    /// The person may not write it, or may not replace a file in its folder.
    NoPermission,
}

/// How a file writes its characters. Only a byte order mark names another encoding than UTF-8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    /// The encoding, and the length of its byte order mark.
    fn of(bytes: &[u8]) -> (Self, usize) {
        match bytes {
            [0xef, 0xbb, 0xbf, ..] => (Self::Utf8, 3),
            [0xff, 0xfe, ..] => (Self::Utf16Le, 2),
            [0xfe, 0xff, ..] => (Self::Utf16Be, 2),
            _ => (Self::Utf8, 0),
        }
    }

    fn write(self, c: char, bytes: &mut Vec<u8>) {
        match self {
            Self::Utf8 => bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            Self::Utf16Le => bytes.extend(c.encode_utf16(&mut [0; 2]).iter().flat_map(|unit| unit.to_le_bytes())),
            Self::Utf16Be => bytes.extend(c.encode_utf16(&mut [0; 2]).iter().flat_map(|unit| unit.to_be_bytes())),
        }
    }
}

/// A file's bytes, and its text for an editor.
#[derive(Clone)]
pub struct File {
    bytes: Arc<[u8]>,
    text: Arc<str>,
    read_only: Option<ReadOnly>,
    on_disk: bool,
}

impl fmt::Debug for File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("File")
            .field("bytes", &self.bytes.len())
            .field("read_only", &self.read_only)
            .field("on_disk", &self.on_disk)
            .finish_non_exhaustive()
    }
}

impl From<&str> for File {
    fn from(text: &str) -> Self {
        Self::new(text.as_bytes().to_vec(), None)
    }
}

impl From<String> for File {
    fn from(text: String) -> Self {
        Self::new(text.into_bytes(), None)
    }
}

impl File {
    /// A file that is on disk with these bytes. A byte that is no text in the file's encoding shows as U+FFFD.
    pub(crate) fn new(bytes: Vec<u8>, read_only: Option<ReadOnly>) -> Self {
        let text: String = Characters::of(&bytes).chars.iter().collect();
        Self { bytes: bytes.into(), text: text.into(), read_only, on_disk: true }
    }

    /// The same text, once its file is deleted.
    #[must_use]
    pub fn deleted(self) -> Self {
        Self { on_disk: false, read_only: None, ..self }
    }

    /// The text an editor shows.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The bytes on disk, or the last ones there were.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Whether the file was on disk when this was read.
    #[must_use]
    pub fn is_on_disk(&self) -> bool {
        self.on_disk
    }

    /// Why the file takes no edit, when it takes none.
    #[must_use]
    pub fn read_only(&self) -> Option<ReadOnly> {
        self.read_only
    }

    /// The file's bytes once its text is this one. What is in both texts keeps its bytes: the byte order mark, each
    /// line's own ending, and bytes that are no text. A new line ends as the line it is made in, or as the one before it.
    ///
    /// Only the two texts are compared. In a file that mixes line endings, taking out one of several equal lines keeps
    /// the endings of the first ones, whichever was taken out.
    #[must_use]
    pub fn with_text(&self, text: &str) -> Vec<u8> {
        if text == &*self.text {
            return self.bytes.to_vec();
        }
        let old = Characters::of(&self.bytes);
        let new: Vec<char> = text.chars().collect();
        let mut bytes = self.bytes[..old.starts[0]].to_vec();
        Edit { file: &self.bytes, old: &old, new: &new, bytes: &mut bytes, until: Instant::now() + SEARCH }.lines();
        bytes
    }
}

/// A file's characters, `\r\n` as one `\n`, and where the bytes of each begin.
struct Characters {
    encoding: Encoding,
    chars: Vec<char>,
    /// One more than there are characters: the last is the file's end.
    starts: Vec<usize>,
}

impl Characters {
    fn of(bytes: &[u8]) -> Self {
        let (encoding, mark) = Encoding::of(bytes);
        let mut all = Self { encoding, chars: Vec::with_capacity(bytes.len()), starts: Vec::new() };
        let mut at = mark;
        match encoding {
            Encoding::Utf8 => {
                for chunk in bytes[mark..].utf8_chunks() {
                    for c in chunk.valid().chars() {
                        all.push(c, at);
                        at += c.len_utf8();
                    }
                    if !chunk.invalid().is_empty() {
                        all.push(char::REPLACEMENT_CHARACTER, at);
                        at += chunk.invalid().len();
                    }
                }
            }
            Encoding::Utf16Le | Encoding::Utf16Be => {
                let (pairs, odd) = bytes[mark..].as_chunks::<2>();
                let unit = if encoding == Encoding::Utf16Le { u16::from_le_bytes } else { u16::from_be_bytes };
                for c in char::decode_utf16(pairs.iter().map(|pair| unit(*pair))) {
                    // half of a pair is one unit, as U+FFFD is
                    let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
                    all.push(c, at);
                    at += 2 * c.len_utf16();
                }
                if !odd.is_empty() {
                    all.push(char::REPLACEMENT_CHARACTER, at);
                }
            }
        }
        all.starts.push(bytes.len());
        all
    }

    fn push(&mut self, c: char, start: usize) {
        if c == '\n' && self.chars.last() == Some(&'\r') {
            self.chars.pop();
            self.chars.push('\n');
        } else {
            self.chars.push(c);
            self.starts.push(start);
        }
    }
}

/// A file being written anew.
struct Edit<'a> {
    file: &'a [u8],
    old: &'a Characters,
    new: &'a [char],
    bytes: &'a mut Vec<u8>,
    /// When the search for what the texts share ends. Cut short, it finds less, and what it did not find is written
    /// anew: the text is right all the same.
    until: Instant,
}

const SEARCH: Duration = Duration::from_millis(500);

/// What two texts share at their ends: how much at the start, and how much after that at the end.
fn shared_ends<T: PartialEq>(old: &[T], new: &[T]) -> (usize, usize) {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    (start, end)
}

impl Edit<'_> {
    /// Compares line by line, so that a line keeps its own ending, and the lines that differ character by character.
    fn lines(&mut self) {
        let (old, new) = (lines(&self.old.chars), lines(self.new));
        let (old_at, new_at) = (offsets(0, &old), offsets(0, &new));
        let (start, end) = shared_ends(&old, &new);
        let (old_end, new_end) = (old.len() - end, new.len() - end);

        self.keep(0..old_at[start]);
        let (olds, news) = (&old[start..old_end], &new[start..new_end]);
        for op in capture_diff_slices_deadline(Algorithm::Myers, olds, news, Some(self.until)) {
            let (old, new) = (op.old_range(), op.new_range());
            let old = old_at[start + old.start]..old_at[start + old.end];
            if matches!(op, DiffOp::Equal { .. }) {
                self.keep(old);
            } else {
                self.characters(old, new_at[start + new.start]..new_at[start + new.end]);
            }
        }
        self.keep(old_at[old_end]..self.old.chars.len());
    }

    fn characters(&mut self, old: Range<usize>, new: Range<usize>) {
        let (olds, news) = (&self.old.chars[old.clone()], &self.new[new.clone()]);
        let (start, end) = shared_ends(olds, news);
        let (olds, news) = (&olds[start..olds.len() - end], &news[start..news.len() - end]);

        self.keep(old.start..old.start + start);
        for op in capture_diff_slices_deadline(Algorithm::Myers, olds, news, Some(self.until)) {
            let (from, to) = (old.start + start + op.old_range().start, old.start + start + op.old_range().end);
            if matches!(op, DiffOp::Equal { .. }) {
                self.keep(from..to);
            } else {
                let (first, last) = (op.new_range().start, op.new_range().end);
                self.add(new.start + start + first..new.start + start + last, to);
            }
        }
        self.keep(old.end - end..old.end);
    }

    fn keep(&mut self, old: Range<usize>) {
        self.bytes.extend_from_slice(&self.file[self.old.starts[old.start]..self.old.starts[old.end]]);
    }

    /// Writes new characters, at this place of the old text.
    fn add(&mut self, new: Range<usize>, place: usize) {
        for at in new {
            match self.new[at] {
                // text pasted with another system's line endings
                '\r' if self.new.get(at + 1) == Some(&'\n') => {}
                '\n' => self.end_line(place),
                c => self.old.encoding.write(c, self.bytes),
            }
        }
    }

    /// Ends a line as the one it is made in ends, or as the one before when it is made between two.
    fn end_line(&mut self, place: usize) {
        let (before, after) = self.old.chars.split_at(place);
        let previous = || before.iter().rposition(|c| *c == '\n');
        let next = || after.iter().position(|c| *c == '\n').map(|at| place + at);
        let is_between = before.last().is_none_or(|c| *c == '\n');
        match if is_between { previous().or_else(next) } else { next().or_else(previous) } {
            Some(at) => self.keep(at..at + 1),
            None => self.old.encoding.write('\n', self.bytes),
        }
    }
}

fn lines(chars: &[char]) -> Vec<&[char]> {
    chars.split_inclusive(|c| *c == '\n').collect()
}

/// Where each line begins, and where the last one ends.
fn offsets(start: usize, lines: &[&[char]]) -> Vec<usize> {
    let ends = lines.iter().scan(start, |at, line| {
        *at += line.len();
        Some(*at)
    });
    std::iter::once(start).chain(ends).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(bytes: &[u8]) -> File {
        File::new(bytes.to_vec(), None)
    }

    fn utf16(text: &str, bytes_of: fn(u16) -> [u8; 2]) -> Vec<u8> {
        text.encode_utf16().flat_map(bytes_of).collect()
    }

    #[test]
    fn an_editor_gets_text_with_no_mark_and_one_kind_of_line_ending() {
        for (bytes, text) in [
            (b"id: a\n".to_vec(), "id: a\n"),
            (b"id: a\r\nb\nc\r\n".to_vec(), "id: a\nb\nc\n"),
            (b"\xef\xbb\xbfid: a\r\n".to_vec(), "id: a\n"),
            (utf16("\u{feff}ad: ğüş 日本語 😀\r\n", u16::to_le_bytes), "ad: ğüş 日本語 😀\n"),
            (utf16("\u{feff}ad: ğüş 日本語 😀\r\n", u16::to_be_bytes), "ad: ğüş 日本語 😀\n"),
            // a carriage return alone ends no line
            (b"a\rb\r\r\nc".to_vec(), "a\rb\r\nc"),
            (b"caf\xe9: \xff\xfe\n".to_vec(), "caf\u{fffd}: \u{fffd}\u{fffd}\n"),
            (Vec::new(), ""),
        ] {
            assert_eq!(file(&bytes).text(), text);
        }
    }

    #[test]
    fn text_that_did_not_change_gives_the_same_bytes() {
        for bytes in [&b"\xef\xbb\xbfa\r\nb\n\xff\r\r\n"[..], b"\xff\xfea\0\x00\xd8b\0\n", b"\xfe\xff\0a\0", b"\r", b""]
        {
            let file = file(bytes);
            assert_eq!(file.with_text(file.text()), bytes);
        }
    }

    #[test]
    fn an_edit_keeps_what_is_around_it() {
        for (old, text, new) in [
            // two edits, with a line of another ending between them
            (&b"a: 1\r\nb: 2\nc: 3\r\n"[..], "a: 9\nb: 2\nc: 8\n", &b"a: 9\r\nb: 2\nc: 8\r\n"[..]),
            // a new line ends as the one before it, and the first as the one after it
            (b"a\r\nb\n", "a\nx\nb\ny\n", b"a\r\nx\r\nb\ny\n"),
            (b"a\r\nb\r\n", "x\na\nb\n", b"x\r\na\r\nb\r\n"),
            (b"a", "a\nb", b"a\nb"),
            // a line cut in two, and a line changed with another after it
            (b"a\r\nbc\n", "a\nb\nc\n", b"a\r\nb\nc\n"),
            (b"a\r\nb\n", "a\nB\ny\n", b"a\r\nB\ny\n"),
            // the mark stays when nothing else does
            (b"\xef\xbb\xbfa\r\n", "", b"\xef\xbb\xbf"),
            (b"\xef\xbb\xbfa\r\n", "ab\n", b"\xef\xbb\xbfab\r\n"),
            // bytes that are no text, on both sides of the edits and between them
            (b"\xe9 a \xe8 b \xe7\n", "\u{fffd} x \u{fffd} y \u{fffd}\n", b"\xe9 x \xe8 y \xe7\n"),
            // pasted with another system's endings
            (b"a\nb\n", "a\nx\r\ny\r\nb\n", b"a\nx\ny\nb\n"),
        ] {
            assert_eq!(file(old).with_text(text).escape_ascii().to_string(), new.escape_ascii().to_string());
        }
    }

    #[test]
    fn an_edit_is_written_in_the_files_encoding() {
        for bytes_of in [u16::to_le_bytes, u16::to_be_bytes] {
            let old = utf16("\u{feff}ad: a\r\n", bytes_of);
            assert_eq!(file(&old).with_text("ad: İ😀\n語\n"), utf16("\u{feff}ad: İ😀\r\n語\r\n", bytes_of));
        }
    }

    /// A small generator of repeatable numbers (xorshift): a failure is the same one on every run.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, count: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            usize::try_from(self.0 % count as u64).expect("it is below a usize")
        }
    }

    /// Whatever the file holds, one replaced stretch changes no byte before it or after it.
    #[test]
    fn every_byte_outside_an_edit_stays() {
        let mut dice = Dice(0x5eed);
        let pieces: [&[u8]; 9] =
            [b"id: ", b"\r\n", b"\n", b"\r", b"\xff", b"\xc4", "ğ".as_bytes(), "語".as_bytes(), "😀".as_bytes()];
        for round in 0..4000 {
            let mut bytes = if round % 3 == 0 { b"\xef\xbb\xbf".to_vec() } else { Vec::new() };
            for _ in 0..dice.below(40) {
                bytes.extend_from_slice(pieces[dice.below(pieces.len())]);
            }
            let old = Characters::of(&bytes);
            let from = dice.below(old.chars.len() + 1);
            let to = from + dice.below(old.chars.len() - from + 1);
            let text: String = old.chars[..from].iter().chain(&['Ω']).chain(&old.chars[to..]).collect();

            let mut expected = bytes[..old.starts[from]].to_vec();
            expected.extend_from_slice("Ω".as_bytes());
            expected.extend_from_slice(&bytes[old.starts[to]..]);
            let written = file(&bytes).with_text(&text);
            assert_eq!(written.escape_ascii().to_string(), expected.escape_ascii().to_string(), "round {round}");
        }
    }

    /// Whatever two texts share, the bytes written read as the new one.
    #[test]
    fn what_is_written_reads_as_the_text() {
        let mut dice = Dice(0xbeef);
        let words = ["a", "b", "\n", "ğ", "日本", "id: x\n", "- y\n"];
        for round in 0..4000 {
            let mut text = |ending: bool| {
                let words = (0..dice.below(30)).map(|_| words[dice.below(words.len())]);
                let text = words.collect::<String>();
                if ending { text.replace('\n', if dice.below(2) == 0 { "\r\n" } else { "\n" }) } else { text }
            };
            let (old, new) = (text(true) + &text(true), text(false));
            for bytes in [old.clone().into_bytes(), utf16(&format!("\u{feff}{old}"), u16::to_le_bytes)] {
                let written = file(&bytes).with_text(&new);
                assert_eq!(file(&written).text(), new, "round {round}");
            }
        }
    }

    #[test]
    fn a_large_file_rewritten_whole_is_written_soon() {
        let text = |word: &str| {
            (0..60_000).fold(String::new(), |text, n| text + word + &(n * 7919 % 60_013).to_string() + "\r\n")
        };
        let (old, new) = (text("a: "), text("b: ").replace("\r\n", "\n"));
        let started = Instant::now();
        assert_eq!(file(&file(old.as_bytes()).with_text(&new)).text(), new);
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
    }
}
