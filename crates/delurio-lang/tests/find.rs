// Definition and references across a workspace's files: from a client's position to the places a name is given and
// named, and back to the client's ranges. On a made-up flow in Turkish and Japanese (its screens, two catalogs, needs,
// a tutorial, its domain in a folder beside it, a nav, and a second flow with the same state names), and on the CLI's
// examples, read the way a server starts: every file the index reads, found through the snapshot.

use std::sync::Arc;

use delurio_core::nodepath::normalize;
use delurio_core::sources::{Disk, Overlay};
use delurio_lang::find::{Location, definition, offset_in, references};
use delurio_lang::index::{self, Index, Kind, Role};
use delurio_lang::pos::{Encoding, LineIndex, Position};
use delurio_lang::t0::T0;
use delurio_lang::workspace::{Snapshot, Workspace};

const ROOT: &str = "/delurio-lang-find-test/ağaç 日本";

const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: demo.edit
domain: demo.api
title: Düzenle 日本語
context:
  açık: { values: [false, true], initial: false }
  opened: { values: [false, true], initial: false }
guards:
  canSave: \"opened and state in ['düzenliyor', 'saving']\"
effects:
  open: { set: { opened: true } }
failures:
  saving: { from: saveNote, conflict: [CONFLICT] }
main: [SAVE]
initial: düzenliyor
states:
  düzenliyor:
    title: Düzenle ğ ş ı İ
    on:
      SAVE: { say: \"日本語 ğ\", target: saving, guard: canSave, effect: [open] }
      OPEN: [{ target: düzenliyor, guard: \"not opened\", effect: [open] }, düzenliyor]
  saving:
    invoke: { action: saveNote }
    on: { DONE: saved, SAVE: saving, FAIL: düzenliyor }
  saved: { type: final }
assertions:
  - { id: closed, never: \"state == 'saved' and opened == false\", say: \"Kapalı 日本\" }
";

const UI: &str = "schema: delurio-graph/0
kind: ui
id: demo.edit
flow: demo.edit
catalog: catalog/tr.json
locales: [tr, ja]
focus: { saving: working, düzenliyor: [body, { node: save }] }
nodes:
  page: { type: page, role: main, in: [düzenliyor, saving], initialFocus: body }
  body: { type: field, role: textbox, text: { key: Edit.body }, holds: Note.body, in: [düzenliyor] }
  save:
    type: action
    role: button
    name: { oneOf: [Edit.save, 日本.保存] }
    emits: SAVE
    when: \"opened or not opened\"
    in: [düzenliyor]
  working: { type: status, role: status, text: { labelledBy: page }, in: [saving] }
edges:
  - { triggers: [save, saving] }
";

const TR: &str = "{\n  \"Edit.body\": \"Metin ğ\",\n  \"Edit.save\": \"Kaydet\",\n  \"日本.保存\": \"保存\"\n}\n";
const JA: &str = "{\n  \"Edit.body\": \"本文\",\n  \"Edit.save\": \"保存\",\n  \"日本.保存\": \"保存\"\n}\n";

const DOMAIN: &str = "schema: delurio-graph/0
kind: domain
id: demo.api
entities:
  Note: { fields: { id: { type: string }, body: { type: string } } }
actions:
  saveNote: { route: \"PUT /notlar/{id}\", title: Kaydeder 日本, result: { returns: Note } }
policies:
  - { actor: owner, do: [saveNote], read: [Note], write: [Note] }
";

const NEEDS: &str = "schema: delurio-graph/0
kind: needs
id: demo.edit
needs:
  - id: saves
    need: Kaydeder ğ
    evidence:
      - state: saved
      - node: save
";

const TUTORIAL: &str = "schema: delurio-graph/0
kind: tutorial
id: demo.edit.tutorial
flow: demo.edit
steps:
  - show: düzenliyor
    press: save
    after: [SAVE]
  - end: saved
";

const NAV: &str = "schema: delurio-graph/0
kind: nav
id: demo.nav
frames:
  site: { title: Site 日本 }
pages:
  home: { route: /, title: Ana sayfa, frame: site }
entries:
  - { from: frame:site, to: home, how: menu, label: Ana sayfa }
";

fn file(rel: &str) -> String {
    format!("{ROOT}/{rel}")
}

fn made_up() -> Workspace {
    let mut disk = Overlay::new(Arc::new(Disk));
    for (rel, text) in [
        ("edit/flow.yaml", FLOW),
        ("edit/ui.yaml", UI),
        ("edit/catalog/tr.json", TR),
        ("edit/catalog/ja.json", JA),
        ("edit/needs.yaml", NEEDS),
        ("edit/tutorial.yaml", TUTORIAL),
        ("api/domain.yaml", DOMAIN),
        ("nav/nav.yaml", NAV),
    ] {
        disk.put(&file(rel), text);
    }
    let other = FLOW.replace("id: demo.edit", "id: demo.other").replace("domain: demo.api\n", "");
    disk.put(&file("other/flow.yaml"), other);
    Workspace::new(ROOT, Arc::new(disk))
}

fn indexed(snap: &Snapshot) -> Index {
    let mut index = Index::new();
    index.read_all(&mut T0::new(), snap);
    index
}

/// the byte offset of the `n`th (from 0) `what` in a text, plus `plus`
fn nth(text: &str, what: &str, n: usize, plus: usize) -> usize {
    text.match_indices(what).nth(n).unwrap_or_else(|| panic!("{what} #{n}")).0 + plus
}

/// each place as `file:line:column: text`, the line and column 1-based in characters, the file from the root
fn shown(snap: &Snapshot, places: &[Location]) -> Vec<String> {
    places
        .iter()
        .map(|l| {
            let text = snap.text(&l.path).expect("the file");
            let lines = LineIndex::new(&text);
            let p = lines.position(&text, l.bytes.start, Encoding::Utf32);
            let rel = l.path.strip_prefix(ROOT).expect("in the root");
            format!("{rel}:{}:{}: {}", p.line + 1, p.character + 1, &text[l.bytes.clone()])
        })
        .collect()
}

#[test]
fn the_server_reads_every_file_the_index_reads_and_no_other() {
    let snap = made_up().snapshot();
    let files: Vec<String> =
        index::files(&snap).iter().map(|f| f.strip_prefix(ROOT).expect("in").to_string()).collect();
    assert_eq!(
        files,
        [
            "/api/domain.yaml",
            "/edit/catalog/ja.json",
            "/edit/catalog/tr.json",
            "/edit/flow.yaml",
            "/edit/needs.yaml",
            "/edit/tutorial.yaml",
            "/edit/ui.yaml",
            "/nav/nav.yaml",
            "/other/flow.yaml",
        ]
    );
    // a file only in a buffer is read, and one deleted is dropped
    let mut ws = made_up();
    let mut index = indexed(&ws.snapshot());
    let extra = file("third/flow.yaml");
    ws.open(&extra, FLOW.replace("id: demo.edit", "id: demo.third").as_str(), 1);
    index.read_all(&mut T0::new(), &ws.snapshot());
    assert!(!index.file(&extra).is_empty());
    ws.close(&extra);
    index.read_all(&mut T0::new(), &ws.snapshot());
    assert!(index.file(&extra).is_empty());
}

#[test]
fn a_name_goes_to_where_it_is_given_in_another_file() {
    let snap = made_up().snapshot();
    let index = indexed(&snap);
    let (flow, ui, needs, tutorial) =
        (file("edit/flow.yaml"), file("edit/ui.yaml"), file("edit/needs.yaml"), file("edit/tutorial.yaml"));
    let go = |path: &str, text: &str, what: &str, n: usize, plus: usize| {
        shown(&snap, &definition(&index, path, nth(text, what, n, plus)))
    };
    // a state a screen is shown in: its flow's, not the other flow's of the same name
    assert_eq!(go(&ui, UI, "in: [düzenliyor", 0, 5), ["/edit/flow.yaml:18:3: düzenliyor"]);
    // the caret right after the name, past a multi-byte letter
    assert_eq!(go(&ui, UI, "in: [düzenliyor", 0, "in: [düzenliyor".len()), ["/edit/flow.yaml:18:3: düzenliyor"]);
    assert_eq!(go(&needs, NEEDS, "state: saved", 0, 7), ["/edit/flow.yaml:26:3: saved"]);
    assert_eq!(go(&tutorial, TUTORIAL, "show: düzenliyor", 0, 8), ["/edit/flow.yaml:18:3: düzenliyor"]);
    // a node, from the needs and the tutorial
    assert_eq!(go(&needs, NEEDS, "node: save", 0, 6), ["/edit/ui.yaml:11:3: save"]);
    assert_eq!(go(&tutorial, TUTORIAL, "press: save", 0, 7), ["/edit/ui.yaml:11:3: save"]);
    // an event a node emits: each state that handles it
    assert_eq!(go(&ui, UI, "emits: SAVE", 0, 7), ["/edit/flow.yaml:21:7: SAVE", "/edit/flow.yaml:25:24: SAVE"]);
    // a catalog key: each locale's
    assert_eq!(
        go(&ui, UI, "日本.保存", 0, 3),
        ["/edit/catalog/ja.json:4:4: 日本.保存", "/edit/catalog/tr.json:4:4: 日本.保存"]
    );
    // the flow's domain, an action it invokes, an entity a node holds
    assert_eq!(go(&flow, FLOW, "domain: demo.api", 0, 9), ["/api/domain.yaml:3:5: demo.api"]);
    assert_eq!(go(&flow, FLOW, "action: saveNote", 0, 8), ["/api/domain.yaml:7:3: saveNote"]);
    assert_eq!(go(&ui, UI, "holds: Note.body", 0, 7), ["/api/domain.yaml:5:3: Note"]);
    // a flow by id, from its screens and its tutorial
    assert_eq!(go(&ui, UI, "flow: demo.edit", 0, 6), ["/edit/flow.yaml:3:5: demo.edit"]);
    assert_eq!(go(&tutorial, TUTORIAL, "flow: demo.edit", 0, 6), ["/edit/flow.yaml:3:5: demo.edit"]);
    // names an expression reads: a guard, a context variable, a state it compares with
    assert_eq!(go(&flow, FLOW, "guard: canSave", 0, 7), ["/edit/flow.yaml:10:3: canSave"]);
    assert_eq!(go(&ui, UI, "not opened", 0, 4), ["/edit/flow.yaml:8:3: opened"]);
    assert_eq!(go(&flow, FLOW, "'saved'", 0, 1), ["/edit/flow.yaml:26:3: saved"]);
    assert_eq!(go(&flow, FLOW, "['düzenliyor'", 0, 2), ["/edit/flow.yaml:18:3: düzenliyor"]);
    // a frame inside `frame:site`
    assert_eq!(go(&file("nav/nav.yaml"), NAV, "frame:site", 0, 6), ["/nav/nav.yaml:5:3: site"]);
    // on a name where it is given: itself, and where else it is given
    assert_eq!(go(&flow, FLOW, "  saved: {", 0, 2), ["/edit/flow.yaml:26:3: saved"]);
    assert_eq!(go(&flow, FLOW, "SAVE: saving", 0, 0), ["/edit/flow.yaml:21:7: SAVE", "/edit/flow.yaml:25:24: SAVE"]);
    // nowhere: no name there, a word of a title, a key that names nothing
    assert!(go(&flow, FLOW, "Düzenle 日本語", 0, 2).is_empty());
    assert!(go(&flow, FLOW, "schema:", 0, 0).is_empty());
    // the other flow names no domain: its action is given nowhere
    let other = file("other/flow.yaml");
    let text = snap.text(&other).expect("the other flow");
    assert!(go(&other, &text, "action: saveNote", 0, 8).is_empty());
    // and its states are its own
    assert_eq!(go(&other, &text, "initial: düzenliyor", 0, 9), ["/other/flow.yaml:17:3: düzenliyor"]);
}

#[test]
fn every_place_that_names_a_thing_is_found_from_any_of_them() {
    let snap = made_up().snapshot();
    let index = indexed(&snap);
    let (flow, ui) = (file("edit/flow.yaml"), file("edit/ui.yaml"));
    let refs = |path: &str, at: usize, given: bool| shown(&snap, &references(&index, path, at, given));
    // a state, from where it is given: every file of its flow's folder, and not the other flow's
    let saving = nth(FLOW, "  saving:\n", 0, 2);
    let expected = [
        "/edit/flow.yaml:10:49: saving",
        "/edit/flow.yaml:14:3: saving",
        "/edit/flow.yaml:21:37: saving",
        "/edit/flow.yaml:23:3: saving",
        "/edit/flow.yaml:25:30: saving",
        "/edit/ui.yaml:7:10: saving",
        "/edit/ui.yaml:9:52: saving",
        "/edit/ui.yaml:18:75: saving",
        "/edit/ui.yaml:20:24: saving",
    ];
    assert_eq!(refs(&flow, saving, true), expected);
    // the same set from a screen's mention of it, and from the guard's literal; without where it is given
    let without: Vec<&str> = expected.iter().copied().filter(|s| !s.ends_with(":23:3: saving")).collect();
    assert_eq!(refs(&ui, nth(UI, "[saving]", 0, 1), false), without);
    assert_eq!(refs(&flow, nth(FLOW, "'saving'", 0, 1), false), without);
    // a context variable: given, set, and read by expressions in the flow and its screens
    let opened = refs(&ui, nth(UI, "opened or", 0, 0), true);
    assert_eq!(opened.len(), 1 + 1 + 3 + 2, "{opened:#?}");
    assert!(opened.iter().all(|s| s.ends_with(": opened")));
    // a variable with a Turkish name, given and read nowhere else
    assert_eq!(refs(&flow, nth(FLOW, "açık", 0, 0), true), ["/edit/flow.yaml:7:3: açık"]);
    // an action: its domain's, the flow's invoke and failure; not the other flow's, which names no domain
    let save_note = refs(&file("api/domain.yaml"), nth(DOMAIN, "saveNote:", 0, 0), true);
    assert_eq!(
        save_note,
        [
            "/api/domain.yaml:7:3: saveNote",
            "/api/domain.yaml:9:26: saveNote",
            "/edit/flow.yaml:14:19: saveNote",
            "/edit/flow.yaml:24:23: saveNote"
        ]
    );
    // the other flow's action, given nowhere: its own two places
    let other = file("other/flow.yaml");
    let text = snap.text(&other).expect("the other flow");
    assert_eq!(
        refs(&other, nth(&text, "action: saveNote", 0, 8), true),
        ["/other/flow.yaml:13:19: saveNote", "/other/flow.yaml:23:23: saveNote"]
    );
    // a catalog key, from one locale: the other locale's and the screen's
    let key = refs(&file("edit/catalog/tr.json"), nth(TR, "日本.保存", 0, 0), true);
    assert_eq!(
        key,
        [
            "/edit/catalog/ja.json:4:4: 日本.保存",
            "/edit/catalog/tr.json:4:4: 日本.保存",
            "/edit/ui.yaml:14:32: 日本.保存"
        ]
    );
    // an event: each state's handler, `main`, the node that emits it, the tutorial's step
    let save = refs(&ui, nth(UI, "emits: SAVE", 0, 7), true);
    assert_eq!(save.len(), 2 + 1 + 1 + 1, "{save:#?}");
    // a flow by id: its own id, its needs' id, the ui's `flow`, the tutorial's
    let by_id = refs(&flow, nth(FLOW, "id: demo.edit", 0, 4), true);
    assert_eq!(
        by_id,
        [
            "/edit/flow.yaml:3:5: demo.edit",
            "/edit/needs.yaml:3:5: demo.edit",
            "/edit/tutorial.yaml:4:7: demo.edit",
            "/edit/ui.yaml:4:7: demo.edit"
        ]
    );
    // nothing where no name is
    assert!(refs(&flow, 0, true).is_empty());
}

#[test]
fn a_misspelt_name_has_its_places_and_a_renamed_one_moves_with_the_text() {
    let mut ws = made_up();
    let flow = file("edit/flow.yaml");
    let ui = file("edit/ui.yaml");
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &ws.snapshot());
    // the state given as `saved` is renamed where it is given: the old name is given nowhere now
    let renamed = FLOW.replacen("  saved: { type: final }", "  kaydedildi: { type: final }", 1);
    ws.open(&flow, renamed.as_str(), 1);
    let snap = ws.snapshot();
    index.set(&flow, t0.symbols(&snap, &flow));
    let at = nth(NEEDS, "state: saved", 0, 7);
    assert!(definition(&index, &file("edit/needs.yaml"), at).is_empty());
    let left = shown(&snap, &references(&index, &file("edit/needs.yaml"), at, true));
    assert_eq!(
        left,
        [
            "/edit/flow.yaml:25:17: saved",
            "/edit/flow.yaml:28:37: saved",
            "/edit/needs.yaml:8:16: saved",
            "/edit/tutorial.yaml:9:10: saved"
        ]
    );
    // the new name is where it is, in the buffer's text
    let given = definition(&index, &flow, nth(&renamed, "kaydedildi", 0, 3));
    assert_eq!(shown(&snap, &given), ["/edit/flow.yaml:26:3: kaydedildi"]);
    // a client's position, in each encoding, goes to the same byte, and a place comes back as the client's range
    let line = UI.lines().position(|l| l.starts_with("  body:")).expect("the body node") as u32;
    let col8 = UI.lines().nth(line as usize).expect("the line").find("düzenliyor").expect("the state") as u32;
    let byte = nth(UI, "in: [düzenliyor] }", 0, 5);
    for (enc, character) in [(Encoding::Utf8, col8), (Encoding::Utf16, col8), (Encoding::Utf32, col8)] {
        assert_eq!(offset_in(&snap, &ui, Position::new(line, character), enc), Some(byte));
    }
    let target = &definition(&index, &ui, byte)[0];
    let range = target.range_in(&snap, Encoding::Utf16).expect("the file");
    // `  düzenliyor:` on line 18: two spaces, then ten letters, one of them ü (one UTF-16 unit, two bytes)
    assert_eq!((range.start.line, range.start.character, range.end.character), (17, 2, 12));
    let range8 = target.range_in(&snap, Encoding::Utf8).expect("the file");
    assert_eq!(range8.end.character, 13);
    // a place in a file that is gone has no range
    let gone = Location { path: file("nowhere/flow.yaml"), bytes: 0..1 };
    assert_eq!(gone.range_in(&snap, Encoding::Utf16), None);
    // the role of each place is kept: the index says which a rename may write
    let kinds: Vec<(Kind, Role)> =
        index.references(index.at(&ui, byte).expect("a name"), true).iter().map(|(_, s)| (s.kind, s.role)).collect();
    assert!(kinds.contains(&(Kind::State, Role::Expression)) && kinds.contains(&(Kind::State, Role::Definition)));
}

fn examples() -> String {
    normalize(&format!("{}/../../examples", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string()
}

#[test]
fn on_the_examples_each_place_goes_to_a_definition_of_its_name_and_comes_back_in_its_references() {
    let root = examples();
    let snap = Workspace::on_disk(&root).snapshot();
    let index = indexed(&snap);
    let mut nowhere: Vec<String> = Vec::new();
    for (path, s) in index.all() {
        let mid = s.bytes.start + s.bytes.len() / 2;
        let at = index.at(path, mid).expect("the symbol at its own place");
        // one name at a place: no other covers its bytes
        assert!(at == s, "{path}: {s:?} is under {at:?}");
        let given = definition(&index, path, mid);
        let named = references(&index, path, mid, true);
        let here = Location { path: path.to_string(), bytes: s.bytes.clone() };
        assert!(named.contains(&here), "{path}: {s:?} is not among its own references");
        for g in &given {
            let text = snap.text(&g.path).expect("the file");
            assert_eq!(&text[g.bytes.clone()], &*s.name, "{path}: {s:?} goes to {g:?}");
            assert!(named.contains(g), "{path}: {s:?}: its definition {g:?} is not among its references");
        }
        if given.is_empty() {
            nowhere.push(s.name.to_string());
        }
    }
    // every place goes somewhere but the sign-in flow qauth.authorize waits for, which the examples do not write
    assert_eq!(nowhere, ["qauth.login"]);
}
