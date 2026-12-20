// Findings on ranges: each ends where the YAML tree's token at its place ends, cut at its line, in Turkish and
// Japanese text (ğ ş ı İ, 日本語) where bytes and UTF-16 units differ; and a finding older than the text says so and
// moves with the text it was found in, through every change since, as an editor sends them.

use std::sync::Arc;

use delurio_core::check::{CheckResult, Level};
use delurio_core::sources::{Disk, Overlay};
use delurio_lang::diag::{Age, Diagnostic, Tier, Tokens, span};
use delurio_lang::pos::{Encoding, LineIndex, Place, Position, Range};
use delurio_lang::workspace::{Change, Snapshot, Workspace};

const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: akış.日本
title: \"Ağaç 日本語 başlık\"   # its title
initial: başla
states:
  başla:
    on: { İLERİ: [bitti, 'iki ğ'], GERİ: geri_日本 }
    say: >-
      Çok satırlı
      bir açıklama
  bitti: { type: final }
";

/// the text the place at the first `needle` (after `nth` of them) is placed on, with the tokens or by the word
fn covered(text: &str, needle: &str, nth: usize, tokens: bool) -> String {
    let at = text.match_indices(needle).nth(nth).unwrap_or_else(|| panic!("{needle} in the text")).0;
    let lines = LineIndex::new(text);
    let place = lines.place(text, at);
    let toks = Tokens::of(text);
    let bytes = span(text, &lines, place, tokens.then_some(&toks));
    text[bytes].to_string()
}

#[test]
fn a_range_ends_where_the_token_at_its_place_ends() {
    let t = |needle: &str| covered(FLOW, needle, 0, true);
    // keys and values
    assert_eq!(t("schema"), "schema");
    assert_eq!(t("delurio-graph/0"), "delurio-graph/0");
    assert_eq!(t("akış.日本"), "akış.日本");
    assert_eq!(t("başla\n"), "başla");
    assert_eq!(t("İLERİ"), "İLERİ");
    // a quoted scalar with its quotes, and from a place inside it to its end
    assert_eq!(t("\"Ağaç"), "\"Ağaç 日本語 başlık\"");
    assert_eq!(t("日本語 başlık"), "日本語 başlık\"");
    assert_eq!(t("'iki ğ'"), "'iki ğ'");
    // a flow collection whole, from its bracket
    assert_eq!(t("{ İLERİ"), "{ İLERİ: [bitti, 'iki ğ'], GERİ: geri_日本 }");
    assert_eq!(t("[bitti"), "[bitti, 'iki ğ']");
    assert_eq!(t("geri_日本"), "geri_日本");
    // a token over lines is cut at its line: a folded scalar is its indicator
    assert_eq!(t(">-"), ">-");
    // no token: a comment's word, and nothing at a line's end
    assert_eq!(t("# its"), "#");
    assert_eq!(t("its title"), "its");
    let end = FLOW.find("\nkind").expect("a line end");
    let lines = LineIndex::new(FLOW);
    let place = lines.place(FLOW, end);
    assert_eq!(span(FLOW, &lines, place, Some(&Tokens::of(FLOW))), end..end);
    // a place before the first line (the YAML reader's line 0) and a column past its line's end
    assert_eq!(FLOW[span(FLOW, &lines, Place::new(0, 0), Some(&Tokens::of(FLOW)))].to_string(), "schema");
    let past = span(FLOW, &lines, Place::new(2, 99), Some(&Tokens::of(FLOW)));
    assert_eq!((past.start, past.end), (FLOW.find("\nid").expect("line 3"), FLOW.find("\nid").expect("line 3")));
}

#[test]
fn without_tokens_a_range_is_the_word_at_its_place() {
    assert_eq!(covered(FLOW, "\"Ağaç", 0, false), "\"Ağaç");
    assert_eq!(covered(FLOW, "{ İLERİ", 0, false), "{");
    assert_eq!(covered(FLOW, "İLERİ", 0, false), "İLERİ:");
}

#[test]
fn a_text_that_is_no_yaml_has_no_tokens() {
    assert!(Tokens::of("a: [b\nc: d\n").is_empty());
    assert!(Tokens::of("a: &x 1\nb: *x\n").is_empty(), "an anchor delurio does not read");
    assert!(!Tokens::of(FLOW).is_empty());
    // a catalog's JSON reads as YAML
    let json = "{\n  \"başlık\": \"Ağaç 日本語\",\n  \"say\": \"x\"\n}\n";
    assert_eq!(covered(json, "\"başlık\"", 0, true), "\"başlık\"");
    assert_eq!(covered(json, "\"Ağaç", 0, true), "\"Ağaç 日本語\"");
    assert!(Tokens::of_file("/a/en.json", json).is_some());
    assert!(Tokens::of_file("/a/src/page.tsx", json).is_none());
}

#[test]
fn ranges_hold_in_every_encoding_and_line_end() {
    for text in [FLOW.to_string(), FLOW.replace('\n', "\r\n")] {
        let lines = LineIndex::new(&text);
        let at = text.find("[bitti").expect("a list");
        let bytes = span(&text, &lines, lines.place(&text, at), Some(&Tokens::of(&text)));
        assert_eq!(&text[bytes.clone()], "[bitti, 'iki ğ']");
        // line 8 (7 from 0): `    on: { İLERİ: [bitti, 'iki ğ'], …`; İ is 2 bytes and 1 UTF-16 unit, ğ 2 bytes and 1 unit
        let prefix = "    on: { İLERİ: ";
        let utf16 = prefix.encode_utf16().count() as u32;
        let token = "[bitti, 'iki ğ']";
        assert_eq!(
            lines.range(&text, bytes.clone(), Encoding::Utf16),
            Range::new(Position::new(7, utf16), Position::new(7, utf16 + token.encode_utf16().count() as u32))
        );
        let utf8 = prefix.len() as u32;
        assert_eq!(
            lines.range(&text, bytes, Encoding::Utf8),
            Range::new(Position::new(7, utf8), Position::new(7, utf8 + token.len() as u32))
        );
        // a token on a CRLF line ends before its \r
        let title =
            span(&text, &lines, lines.place(&text, text.find("\"Ağaç").expect("a title")), Some(&Tokens::of(&text)));
        assert!(!text[title].contains('\r'));
    }
}

const ROOT: &str = "/delurio-lang-diag-test/akış 日本";

fn path(name: &str) -> String {
    format!("{ROOT}/{name}")
}

/// a workspace over a folder that exists only in memory: flow.yaml and ui.yaml
fn workspace() -> Workspace {
    let mut disk = Overlay::new(Arc::new(Disk));
    disk.put(&path("flow.yaml"), FLOW);
    disk.put(&path("ui.yaml"), "schema: delurio-graph/0\nkind: ui\n");
    Workspace::new(ROOT, Arc::new(disk))
}

/// a finding of `tier` at the first `needle` of the file in the snapshot
fn finding_at(snap: &Snapshot, file: &str, needle: &str, tier: Tier) -> Diagnostic {
    let text = snap.text(file).expect("the file");
    let lines = LineIndex::new(&text);
    let place = lines.place(&text, text.find(needle).expect("the needle"));
    let finding = CheckResult {
        rule: "load".into(),
        level: Level::Error,
        file: file.to_string(),
        line: place.line,
        column: place.column,
        message: format!("about {needle}"),
        graph: "akış.日本".into(),
        element: "load".into(),
        notes: Vec::new(),
        baseline_state: None,
    };
    Diagnostic::in_snapshot(finding, tier, Age::of(snap), snap)
}

/// the text a diagnostic covers in the snapshot
fn on(snap: &Snapshot, d: &Diagnostic) -> String {
    let text = snap.text(d.path()).expect("the file");
    let range = d.range_in(snap, Encoding::Utf16);
    let lines = LineIndex::new(&text);
    text[lines.bytes(&text, range, Encoding::Utf16)].to_string()
}

fn typed(ws: &mut Workspace, file: &str, at: Position, what: &str, version: i32) {
    let change = Change { range: Some(Range::new(at, at)), text: what.to_string() };
    assert!(ws.change(file, &[change], version, Encoding::Utf16));
}

#[test]
fn a_finding_is_fresh_until_the_text_it_was_found_in_changes() {
    let mut ws = workspace();
    let flow = path("flow.yaml");
    let ui = path("ui.yaml");
    ws.open(&flow, FLOW, 1);
    let snap = ws.snapshot();
    let t0 = finding_at(&snap, &flow, "İLERİ", Tier::T0);
    let t1 = finding_at(&snap, &flow, "İLERİ", Tier::T1);
    assert_eq!((t0.tier.as_str(), t1.tier.as_str()), ("T0", "T1"));
    assert!(!t0.stale(&snap) && !t1.stale(&snap));
    // the same text opened again is no change
    ws.open(&flow, FLOW, 2);
    assert!(!t1.stale(&ws.snapshot()));
    // another file changes: a T0 finding of this one is still of its text; a T1 or T2 finding is older than the text
    ws.open(&ui, "schema: delurio-graph/0\nkind: ui\n", 1);
    assert!(!t1.stale(&ws.snapshot()), "ui.yaml opened as it is on the disk");
    typed(&mut ws, &ui, Position::new(1, 8), " # ğ", 2);
    let snap = ws.snapshot();
    assert!(!t0.stale(&snap));
    assert!(t1.stale(&snap));
    assert!(!t1.stale_within(&snap, [flow.as_str()]), "its unit is flow.yaml alone");
    assert!(t1.stale_within(&snap, [flow.as_str(), ui.as_str()]));
    // its own file changes
    typed(&mut ws, &flow, Position::new(0, 0), "# 日本\n", 3);
    assert!(t0.stale(&ws.snapshot()));
}

#[test]
fn an_older_finding_moves_with_its_token_through_every_change() {
    let mut ws = workspace();
    let flow = path("flow.yaml");
    ws.open(&flow, FLOW, 1);
    let d = finding_at(&ws.snapshot(), &flow, "'iki ğ'", Tier::T1);
    assert_eq!(on(&ws.snapshot(), &d), "'iki ğ'");
    // a line typed above it, then words before it on its line
    typed(&mut ws, &flow, Position::new(0, 0), "# Türkçe ğ ş ı İ 日本語\n", 2);
    assert_eq!(on(&ws.snapshot(), &d), "'iki ğ'");
    typed(&mut ws, &flow, Position::new(8, 10), "日本 ", 3);
    assert_eq!(on(&ws.snapshot(), &d), "'iki ğ'");
    assert_eq!(d.range_in(&ws.snapshot(), Encoding::Utf16).start.line, 8);
    // typed right after it: not taken into it; right before it: it moves on
    let snap = ws.snapshot();
    let text = snap.text(&flow).expect("the text");
    let lines = LineIndex::new(&text);
    let after = lines.position(&text, text.find("'iki ğ'").expect("the token") + "'iki ğ'".len(), Encoding::Utf16);
    let before = lines.position(&text, text.find("'iki ğ'").expect("the token"), Encoding::Utf16);
    typed(&mut ws, &flow, after, "x", 4);
    typed(&mut ws, &flow, before, "y", 5);
    assert_eq!(on(&ws.snapshot(), &d), "'iki ğ'");
    // the whole text sent again (a change with no range): followed as one change
    let whole = ws.snapshot().text(&flow).expect("the text").replacen("başla:\n", "başla_日本:\n", 1);
    assert!(ws.change(&flow, &[Change { range: None, text: whole }], 6, Encoding::Utf16));
    assert_eq!(on(&ws.snapshot(), &d), "'iki ğ'");
    // its own text changed: what was put in its place
    let snap = ws.snapshot();
    let text = snap.text(&flow).expect("the text");
    let lines = LineIndex::new(&text);
    let start = text.find("'iki ğ'").expect("the token") + 1;
    let r = lines.range(&text, start..start + "iki".len(), Encoding::Utf16);
    assert!(ws.change(&flow, &[Change { range: Some(r), text: "üç".into() }], 7, Encoding::Utf16));
    assert_eq!(on(&ws.snapshot(), &d), "'üç ğ'");
}

#[test]
fn a_closed_buffer_moves_its_findings_to_the_disks_text() {
    let mut ws = workspace();
    let flow = path("flow.yaml");
    let edited = format!("# önce\n{FLOW}");
    ws.open(&flow, edited.as_str(), 1);
    let d = finding_at(&ws.snapshot(), &flow, "İLERİ", Tier::T1);
    assert_eq!(d.range_in(&ws.snapshot(), Encoding::Utf16).start.line, 8);
    ws.close(&flow);
    let snap = ws.snapshot();
    assert!(d.stale(&snap));
    assert_eq!(on(&snap, &d), "İLERİ");
    assert_eq!(d.range_in(&snap, Encoding::Utf16).start.line, 7);
}

#[test]
fn a_change_the_workspace_did_not_see_places_a_finding_again() {
    let mut ws = workspace();
    let flow = path("flow.yaml");
    let snap = ws.snapshot();
    let d = finding_at(&snap, &flow, "bitti:", Tier::T2);
    assert!(d.bytes_in(&snap).is_some());
    ws.changed_on_disk(&flow);
    let snap = ws.snapshot();
    assert!(d.stale(&snap));
    assert_eq!(d.bytes_in(&snap), None);
    // placed again at its line and column, by the word there
    assert_eq!(on(&snap, &d), "bitti:");
}

#[test]
fn changes_too_old_to_follow_place_a_finding_again() {
    let mut ws = workspace();
    let flow = path("flow.yaml");
    ws.open(&flow, FLOW, 1);
    let d = finding_at(&ws.snapshot(), &flow, "bitti:", Tier::T1);
    // one key typed and taken back, over and over: more changes than are kept
    for v in 0..2100 {
        typed(&mut ws, &flow, Position::new(0, 0), "ğ", 2 * v + 2);
        let r = Range::new(Position::new(0, 0), Position::new(0, 1));
        assert!(ws.change(&flow, &[Change { range: Some(r), text: String::new() }], 2 * v + 3, Encoding::Utf16));
    }
    let snap = ws.snapshot();
    assert_eq!(d.bytes_in(&snap), None);
    assert_eq!(on(&snap, &d), "bitti:");
    // a finding of a later snapshot still moves
    let later = finding_at(&snap, &flow, "bitti:", Tier::T1);
    typed(&mut ws, &flow, Position::new(0, 0), "# x\n", 9000);
    assert_eq!(on(&ws.snapshot(), &later), "bitti");
}
