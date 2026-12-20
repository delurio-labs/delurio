// Positions converted between delurio-core's places (1-based line, UTF-16 column, lines ending at `\n`), byte
// offsets and LSP positions (UTF-8, UTF-16 and UTF-32; lines ending at `\n`, `\r\n` or `\r`), on Turkish and Japanese
// text, where bytes and UTF-16 units differ, and on a character outside the BMP, where UTF-16 and UTF-32 differ.

use delurio_core::schemas::validate_file;
use delurio_core::yaml;
use delurio_lang::pos::{Encoding, LineIndex, Place, Position, Range, apply_change, count};

const TR: &str = "başlık: Ağaç şişi ılık İzmir\nid: öğrenci\n";
const JA: &str = "title: 日本語のタイトル\nsay: こんにちは😀世界\n";

fn at(text: &str, needle: &str) -> usize {
    text.find(needle).unwrap_or_else(|| panic!("{needle:?} in {text:?}"))
}

#[test]
fn turkish_letters_are_two_bytes_and_one_unit() {
    let index = LineIndex::new(TR);
    let izmir = at(TR, "İzmir");
    // "başlık: Ağaç şişi ılık " is 23 characters, and ş ı ğ ç ş ş ı ı (8 of them) take two bytes each
    assert_eq!(izmir, 31);
    assert_eq!(index.position(TR, izmir, Encoding::Utf16), Position::new(0, 23));
    assert_eq!(index.position(TR, izmir, Encoding::Utf32), Position::new(0, 23));
    assert_eq!(index.position(TR, izmir, Encoding::Utf8), Position::new(0, 31));
    assert_eq!(index.place(TR, izmir), Place::new(1, 24));
    for enc in [Encoding::Utf8, Encoding::Utf16, Encoding::Utf32] {
        assert_eq!(index.offset(TR, index.position(TR, izmir, enc), enc), izmir, "{enc:?}");
    }
    assert_eq!(index.place_offset(TR, Place::new(1, 24)), izmir);
    // the second line: "id: öğrenci", ğ after ö
    let g = at(TR, "ğrenci");
    assert_eq!(index.position(TR, g, Encoding::Utf16), Position::new(1, 5));
    assert_eq!(index.place(TR, g), Place::new(2, 6));
    // İ (U+0130) lowercases to two characters in Unicode: nothing here changes case, so its offsets stay its own
    assert_eq!("İ".len(), 2);
    assert_eq!(count("İ", Encoding::Utf16), 1);
}

#[test]
fn japanese_is_three_bytes_and_one_unit_and_an_emoji_two_units() {
    let index = LineIndex::new(JA);
    let world = at(JA, "世界");
    // "say: こんにちは" is 10 characters and 10 units; 😀 is one character, two UTF-16 units, four bytes
    assert_eq!(index.position(JA, world, Encoding::Utf32), Position::new(1, 11));
    assert_eq!(index.position(JA, world, Encoding::Utf16), Position::new(1, 12));
    assert_eq!(index.position(JA, world, Encoding::Utf8), Position::new(1, 5 + 5 * 3 + 4));
    assert_eq!(index.place(JA, world), Place::new(2, 13));
    assert_eq!(index.place_offset(JA, Place::new(2, 13)), world);
    // half of the surrogate pair is the emoji's start
    let emoji = at(JA, "😀");
    assert_eq!(index.offset(JA, Position::new(1, 11), Encoding::Utf16), emoji);
    assert_eq!(index.offset(JA, Position::new(1, 10), Encoding::Utf16), emoji);
    assert_eq!(index.offset(JA, Position::new(1, 12), Encoding::Utf16), world);
    assert_eq!(index.place_offset(JA, Place::new(2, 12)), emoji);
    // a byte inside 日 is 日's start
    let ni = at(JA, "日本語");
    assert_eq!(index.offset(JA, Position::new(0, 8), Encoding::Utf8), ni);
    assert_eq!(index.position(JA, ni + 1, Encoding::Utf16), index.position(JA, ni, Encoding::Utf16));
}

#[test]
fn past_the_end_is_the_end_of_the_line_or_of_the_text() {
    let index = LineIndex::new(TR);
    let line_end = at(TR, "\n");
    assert_eq!(index.offset(TR, Position::new(0, 999), Encoding::Utf16), line_end);
    assert_eq!(index.offset(TR, Position::new(9, 0), Encoding::Utf16), TR.len());
    assert_eq!(index.place_offset(TR, Place::new(1, 999)), line_end);
    assert_eq!(index.place_offset(TR, Place::new(9, 1)), TR.len());
    // line 0 is the YAML reader's place before the first line
    assert_eq!(index.place_offset(TR, Place::new(0, 0)), 0);
    assert_eq!(index.position(TR, TR.len() + 5, Encoding::Utf16), Position::new(2, 0));
    assert_eq!(index.lines(), 3);
    let empty = LineIndex::new("");
    assert_eq!(empty.lines(), 1);
    assert_eq!(empty.position("", 0, Encoding::Utf16), Position::new(0, 0));
    assert_eq!(empty.place("", 0), Place::new(1, 1));
}

#[test]
fn a_line_ends_at_crlf_and_cr_for_lsp_and_at_lf_for_the_checker() {
    let text = "a: ğ\r\nb: ş\rc: ı\n";
    let index = LineIndex::new(text);
    // LSP: three lines and the empty one after the last break
    assert_eq!(index.lines(), 4);
    let c = at(text, "c:");
    assert_eq!(index.position(text, c, Encoding::Utf16), Position::new(2, 0));
    // the checker: `\r` ends no line, so c is on line 2, after "b: ş\r"
    assert_eq!(index.place(text, c), Place::new(2, 6));
    assert_eq!(index.place_offset(text, Place::new(2, 6)), c);
    // the `\r` of `\r\n` is the line's last unit for the checker, and no character of the line for LSP
    let cr = at(text, "\r\n");
    assert_eq!(index.place(text, cr), Place::new(1, 5));
    assert_eq!(index.position(text, cr, Encoding::Utf16), Position::new(0, 4));
    assert_eq!(index.position(text, cr + 1, Encoding::Utf16), Position::new(0, 4));
    assert_eq!(index.offset(text, Position::new(0, 99), Encoding::Utf16), cr);
    assert_eq!(index.line_range(1), Some(at(text, "b:")..at(text, "\rc:")));
}

#[test]
fn every_offset_goes_there_and_back() {
    let text = format!("{TR}{JA}\r\nson: 😀ğ\rx");
    let index = LineIndex::new(&text);
    for (offset, _) in text.char_indices().chain([(text.len(), ' ')]) {
        let place = index.place(&text, offset);
        let back = index.place_offset(&text, place);
        // the `\n` of a `\r\n` is no place of the checker's own: it is the `\r`'s line's end
        let crlf = text.as_bytes().get(offset) == Some(&b'\n') && offset > 0 && text.as_bytes()[offset - 1] == b'\r';
        if !crlf {
            assert_eq!(back, offset, "place {place:?} of {offset}");
        }
        for enc in [Encoding::Utf8, Encoding::Utf16, Encoding::Utf32] {
            let pos = index.position(&text, offset, enc);
            let back = index.offset(&text, pos, enc);
            if !crlf {
                assert_eq!(back, offset, "{enc:?} {pos:?} of {offset}");
            }
            assert_eq!(index.position_place(&text, pos, enc), index.place(&text, back));
        }
    }
}

#[test]
fn the_checkers_places_land_on_what_they_name() {
    // a node's offset from the YAML reader is in UTF-16 units; its place is the reader's own line and column
    let text = "schema: delurio-graph/0\nbaşlık: ğüşıİ 日本語 😀\nid: x\nanahtar: değer\n";
    let parsed = yaml::parse_document(text);
    let index = LineIndex::new(text);
    let map = parsed.doc.contents.as_ref().and_then(|n| n.as_map()).expect("a map");
    for pair in &map.items {
        let name = pair.key_string();
        let units = pair.key.as_ref().expect("a key").range()[0];
        let byte = index.utf16_offset(text, units);
        assert!(text[byte..].starts_with(&name), "{name} at {byte}");
        let at = parsed.line_pos(units);
        assert_eq!(index.place(text, byte), Place::new(at.line, at.column), "{name}");
        assert_eq!(index.place_offset(text, Place::from(at)), byte);
    }
}

#[test]
fn a_schema_finding_after_turkish_and_japanese_text_lands_on_its_key() {
    // a flow's state named in Turkish and Japanese, with a key the schema refuses after them on its line
    let dir = std::env::temp_dir().join(format!("delurio-lang-pos-{}", std::process::id())).join("ğüş 日本");
    std::fs::create_dir_all(&dir).expect("a folder");
    let text = "schema: delurio-graph/0\nkind: flow\nid: ödeme.日本\ninitial: başla\nstates:\n  başla: { title: 'Ağaç 日本語 😀', yanlış: 1 }\n";
    let file = dir.join("flow.yaml");
    std::fs::write(&file, text).expect("written");
    let findings = validate_file(&file.to_string_lossy());
    std::fs::remove_dir_all(dir.parent().expect("a parent")).ok();
    let index = LineIndex::new(text);
    let wrong = findings.iter().find(|f| f.message.contains("yanlış")).expect("the key the schema refuses");
    let byte = index.place_offset(text, Place::new(wrong.line, wrong.column));
    assert!(text[byte..].starts_with("yanlış"), "{wrong:?} at {byte}: {:?}", &text[byte..]);
    let pos = index.place_position(text, Place::new(wrong.line, wrong.column), Encoding::Utf16);
    // "  başla: { title: 'Ağaç 日本語 😀', " is 32 characters, 33 UTF-16 units
    assert_eq!(pos, Position::new(5, 33));
    assert_eq!(index.place_position(text, Place::new(wrong.line, wrong.column), Encoding::Utf32), Position::new(5, 32));
}

#[test]
fn an_lsp_change_replaces_its_range() {
    let text = "a: ğ\nb: 日本😀語\n";
    // the emoji, by UTF-16 units 5..7 of line 1
    let r = Range::new(Position::new(1, 5), Position::new(1, 7));
    assert_eq!(apply_change(text, r, "ş", Encoding::Utf16), "a: ğ\nb: 日本ş語\n");
    let r = Range::new(Position::new(1, 5), Position::new(1, 6));
    assert_eq!(apply_change(text, r, "", Encoding::Utf32), "a: ğ\nb: 日本語\n");
    // typing at the end of the first line, by UTF-8 bytes
    let r = Range::new(Position::new(0, 5), Position::new(0, 5));
    assert_eq!(apply_change(text, r, "ı", Encoding::Utf8), "a: ğı\nb: 日本😀語\n");
    // a range past the end appends
    let r = Range::new(Position::new(9, 0), Position::new(9, 0));
    assert_eq!(apply_change(text, r, "İ", Encoding::Utf16), "a: ğ\nb: 日本😀語\nİ");
}

#[test]
fn the_encoding_is_the_clients_first_that_is_spoken() {
    assert_eq!(Encoding::negotiate(["utf-32", "utf-16"]), Encoding::Utf32);
    assert_eq!(Encoding::negotiate(["latin-1", "utf-8"]), Encoding::Utf8);
    assert_eq!(Encoding::negotiate([]), Encoding::Utf16);
    assert_eq!(Encoding::Utf8.as_str(), "utf-8");
}
