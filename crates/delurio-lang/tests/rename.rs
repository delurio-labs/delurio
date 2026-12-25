// Rename (F2), as F(lsp.serve) `renaming` says: every place in every file that names an id alone gets the new name, as
// one edit; an expression or a read-only file that names it refuses the rename, and the answer names the place. On a
// made-up product in Turkish and Japanese (a flow, its screens, catalogs, needs, tutorial and binding, a binding of it
// in another folder, its domain, a nav and the file the extractor generated for it, the product's gaps, a second flow
// that invokes the first), and on the CLI's examples: every name renamed and back gives the same bytes.

use std::collections::BTreeMap;
use std::sync::Arc;

use delurio_core::nodepath::normalize;
use delurio_core::sources::{Disk, Overlay};
use delurio_lang::find::{Location, offset_in};
use delurio_lang::index::{Index, Kind, Role};
use delurio_lang::pos::{Encoding, Position};
use delurio_lang::rename::{Refusal, prepare, rename};
use delurio_lang::t0::T0;
use delurio_lang::workspace::{Snapshot, Workspace};

const ROOT: &str = "/delurio-lang-rename-test/ağaç 日本";

const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: demo.edit
domain: demo.api
title: Düzenle 日本語
context:
  opened: { values: [false, true], initial: false }
guards:
  canSave: \"opened\"
effects:
  open: { set: { opened: true } }
failures:
  saving: { from: saveNote, conflict: [CONFLICT] }
main: [SAVE]
initial: editing
states:
  editing:
    title: Düzenle ğ ş ı İ
    on:
      SAVE: { say: \"日本語 ğ\", target: saving, guard: canSave, effect: [open] }
      OPEN: [{ target: editing, guard: \"not opened\" }, editing]
  saving:
    invoke: { action: saveNote }
    on: { DONE: saved, FAIL.conflict: editing }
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
focus: { saving: working, editing: [body] }
nodes:
  page: { type: page, role: main, in: [editing, saving], initialFocus: body }
  body: { type: field, role: textbox, text: { key: Edit.body }, in: [editing] }
  save: { type: action, role: button, name: { key: Edit.save }, emits: SAVE, in: [editing] }
  working: { type: status, role: status, text: { key: Edit.body }, in: [saving], when: \"state != 'editing'\" }
";

const TR: &str = "{\n  \"Edit.body\": \"Metin ğ\",\n  \"Edit.save\": \"Kaydet\"\n}\n";
const JA: &str = "{\n  \"Edit.body\": \"本文\",\n  \"Edit.save\": \"保存\"\n}\n";

const NEEDS: &str = "schema: delurio-graph/0
kind: needs
id: demo.edit
needs:
  - id: saves
    need: Kaydeder ğ
    evidence:
      - state: saved
      - node: save
  - id: erases
    need: Siler 日本
    missing: later
";

const GAPS: &str = "schema: delurio-graph/0
kind: gaps
id: demo
gaps:
  demo.edit: [erases]
";

const CLAIMS: &str = "schema: delurio-graph/0
kind: claims
id: demo
sources: { api: { openapi: api.json } }
claims:
  api:
    POST /notes: { flows: [demo.edit, demo.other] }
";

const TUTORIAL: &str = "schema: delurio-graph/0
kind: tutorial
id: demo.edit.tutorial
flow: demo.edit
steps:
  - show: editing
    press: save
    after: [SAVE]
  - end: saved
";

const BINDING: &str = "schema: delurio-graph/0
kind: binding
flow: demo.edit
apps:
  notes: http://127.0.0.1:3000
scenarios:
  owner:
    given: { opened: false }
    open: \"{notes}/notlar/ğ\"
states:
  saved: { text: Kaydedildi 日本 }
nodes:
  save: { role: button, name: Kaydet, before: { editing: [{ click: { text: Menü } }] } }
events:
  OPEN: [{ click: { text: Aç } }]
effects:
  saveNote: [{ run: \"true\" }]
";

// a binding of the same flow, in a folder of bindings: its names are the flow's
const ELSEWHERE: &str = "schema: delurio-graph/0
kind: binding
flow: demo.edit
apps:
  notes: http://127.0.0.1:3000
states:
  editing: { url: \"{notes}/notlar/*\" }
";

const DOMAIN: &str = "schema: delurio-graph/0
kind: domain
id: demo.api
entities:
  Note: { fields: { id: { type: string } } }
actions:
  saveNote: { route: \"PUT /notlar/{id}\", title: Kaydeder 日本, result: { returns: Note } }
policies:
  - { actor: owner, do: [saveNote], read: [Note], write: [Note] }
";

const OTHER: &str = "schema: delurio-graph/0
kind: flow
id: demo.other
title: Başka 日本
initial: opening
states:
  opening:
    invoke: { flow: demo.edit }
    on: { DONE: done }
  done: { type: final }
";

const NAV: &str = "schema: delurio-graph/0
kind: nav
id: demo.nav
extends: nav.extracted.yaml
catalog: catalog/tr.json
frames:
  site: { title: Site 日本 }
pages:
  home: { route: /, title: Nav.home, frame: site }
entries:
  - { from: frame:site, to: home, how: menu, label: Ana sayfa }
extract:
  titles: { home: Nav.home }
  entries:
    frame:site->home menu: { label: Nav.home }
";

const EXTRACTED: &str = "schema: delurio-graph/0
kind: nav
id: demo.nav
pages:
  start: { route: /start, title: Başla }
  list: { route: /liste, title: Liste }
entries:
  - { from: start, to: list, how: link, label: Liste }
";

const NAV_TR: &str = "{\n  \"Nav.home\": \"Ana sayfa ğ\"\n}\n";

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
        ("edit/binding.yaml", BINDING),
        ("bindings/edit.binding.yaml", ELSEWHERE),
        ("api/domain.yaml", DOMAIN),
        ("other/flow.yaml", OTHER),
        ("nav/nav.yaml", NAV),
        ("nav/nav.extracted.yaml", EXTRACTED),
        ("nav/catalog/tr.json", NAV_TR),
        ("needs.gaps.yaml", GAPS),
        ("claims.yaml", CLAIMS),
    ] {
        disk.put(&file(rel), text);
    }
    Workspace::new(ROOT, Arc::new(disk))
}

fn indexed(snap: &Snapshot) -> Index {
    let mut index = Index::new();
    index.read_all(&mut T0::new(), snap);
    index
}

/// the byte offset of the nth `needle` in a file, plus `into`
fn at(snap: &Snapshot, rel: &str, needle: &str, nth: usize, into: usize) -> usize {
    let text = snap.text(&file(rel)).unwrap();
    text.match_indices(needle).nth(nth).unwrap_or_else(|| panic!("{needle} #{nth} in {rel}")).0 + into
}

fn writable(_: &str) -> bool {
    false
}

/// the places as `<file>:<line>:<column>` (line and column from 1, the column in UTF-16 units)
fn shown(snap: &Snapshot, places: &[Location]) -> Vec<String> {
    places
        .iter()
        .map(|l| {
            let r = l.range_in(snap, Encoding::Utf16).unwrap();
            let rel = l.path.strip_prefix(ROOT).unwrap();
            format!("{rel}:{}:{}", r.start.line + 1, r.start.character + 1)
        })
        .collect()
}

/// the snapshot with the rename's texts written over it, and its index
fn applied(ws: &mut Workspace, texts: Vec<(String, String)>) -> (Snapshot, Index) {
    for (path, text) in texts {
        ws.open(&path, text, 1);
    }
    let snap = ws.snapshot();
    let index = indexed(&snap);
    (snap, index)
}

#[test]
fn a_state_is_renamed_in_every_file_that_names_it_alone() {
    let mut ws = made_up();
    let snap = ws.snapshot();
    let index = indexed(&snap);
    // from the binding in another folder, on the state it binds
    let offset = at(&snap, "bindings/edit.binding.yaml", "editing", 0, 2);
    let r = rename(&index, &snap, &file("bindings/edit.binding.yaml"), offset, "writing", &writable);
    // `editing` is read by an expression of the screens (`state != 'editing'`)
    let Err(Refusal::InExpression(places)) = r else { panic!("{r:?}") };
    assert_eq!(shown(&snap, &places), ["/edit/ui.yaml:12:99"]);
    assert!(Refusal::InExpression(places).message(&snap).ends_with(": edit/ui.yaml:12"), "names the place");

    // with the expression gone, every place: the flow's key, `initial`, targets, the screens' `in` and `focus`, the
    // tutorial, both bindings (a state's key, a node's `before`)
    let ui = file("edit/ui.yaml");
    ws.open(&ui, UI.replace(", when: \"state != 'editing'\"", ""), 1);
    let snap = ws.snapshot();
    let index = indexed(&snap);
    let offset = at(&snap, "edit/flow.yaml", "  editing:", 0, 4);
    let done = rename(&index, &snap, &file("edit/flow.yaml"), offset, "writing", &writable).unwrap();
    assert_eq!((done.kind, done.from.as_str(), done.to.as_str()), (Kind::State, "editing", "writing"));
    assert_eq!(
        shown(&snap, &done.places),
        [
            "/bindings/edit.binding.yaml:7:3",
            "/edit/binding.yaml:13:49",
            "/edit/flow.yaml:15:10",
            "/edit/flow.yaml:17:3",
            "/edit/flow.yaml:21:24",
            "/edit/flow.yaml:21:56",
            "/edit/flow.yaml:24:39",
            "/edit/tutorial.yaml:6:11",
            "/edit/ui.yaml:7:27",
            "/edit/ui.yaml:9:40",
            "/edit/ui.yaml:10:70",
            "/edit/ui.yaml:11:83",
        ]
    );
    // written, the new name has the places the old one had, and the old one has none
    let before = index.references(index.at(&file("edit/flow.yaml"), offset).unwrap(), true).len();
    let texts = done.texts(&snap);
    assert_eq!(texts.len(), 5, "five files");
    let (snap, index) = applied(&mut ws, texts);
    let renamed = index.at(&file("edit/flow.yaml"), at(&snap, "edit/flow.yaml", "  writing:", 0, 4)).unwrap();
    assert_eq!(index.references(renamed, true).len(), before);
    assert!(index.all().all(|(_, s)| !(s.kind == Kind::State && &*s.name == "editing")));
    // and renamed back, every file is as it was
    let back = rename(
        &index,
        &snap,
        &file("edit/flow.yaml"),
        at(&snap, "edit/flow.yaml", "writing", 0, 0),
        "editing",
        &writable,
    )
    .unwrap();
    for (path, text) in back.texts(&snap) {
        let was = made_up().snapshot().text(&path).unwrap();
        let was = if path == ui { UI.replace(", when: \"state != 'editing'\"", "") } else { was.to_string() };
        assert_eq!(text, was, "{path}");
    }
}

#[test]
fn a_flow_is_renamed_where_any_file_names_it_by_id() {
    let ws = made_up();
    let snap = ws.snapshot();
    let index = indexed(&snap);
    let offset = at(&snap, "edit/flow.yaml", "id: demo.edit", 0, 6);
    let (place, kind, name) = prepare(&index, &snap, &file("edit/flow.yaml"), offset, &writable).unwrap();
    assert_eq!((kind, name.as_str()), (Kind::Flow, "demo.edit"));
    assert_eq!(shown(&snap, &[place]), ["/edit/flow.yaml:3:5"]);
    let done = rename(&index, &snap, &file("edit/flow.yaml"), offset, "demo.write", &writable).unwrap();
    assert_eq!(
        shown(&snap, &done.places),
        [
            "/bindings/edit.binding.yaml:3:7",
            "/claims.yaml:7:28",
            "/edit/binding.yaml:3:7",
            "/edit/flow.yaml:3:5",
            "/edit/needs.yaml:3:5",
            "/edit/tutorial.yaml:4:7",
            "/edit/ui.yaml:4:7",
            "/needs.gaps.yaml:5:3",
            "/other/flow.yaml:8:21",
        ]
    );
}

#[test]
fn an_action_a_binding_checks_and_a_catalog_key_a_nav_names_are_renamed_too() {
    let ws = made_up();
    let snap = ws.snapshot();
    let index = indexed(&snap);
    // the domain's action: its policy, the flow's invoke and `failures`, the binding's check of its effects
    let offset = at(&snap, "api/domain.yaml", "saveNote", 0, 1);
    let done = rename(&index, &snap, &file("api/domain.yaml"), offset, "storeNote", &writable).unwrap();
    assert_eq!(
        shown(&snap, &done.places),
        [
            "/api/domain.yaml:7:3",
            "/api/domain.yaml:9:26",
            "/edit/binding.yaml:17:3",
            "/edit/flow.yaml:13:19",
            "/edit/flow.yaml:23:23",
        ]
    );
    // a key of the nav's catalog: the pages' title, the extractor's titles and its entry's label; the entry's
    // `label: Ana sayfa` is words
    let offset = at(&snap, "nav/catalog/tr.json", "Nav.home", 0, 0);
    let done = rename(&index, &snap, &file("nav/catalog/tr.json"), offset, "Nav.start", &writable).unwrap();
    assert_eq!(
        shown(&snap, &done.places),
        ["/nav/catalog/tr.json:2:4", "/nav/nav.yaml:9:28", "/nav/nav.yaml:13:19", "/nav/nav.yaml:15:37"]
    );
    // a frame: its key, a page's `frame`, an entry's `from: frame:` and the extractor's entry key
    let offset = at(&snap, "nav/nav.yaml", "site:", 0, 0);
    let done = rename(&index, &snap, &file("nav/nav.yaml"), offset, "chrome", &writable).unwrap();
    let texts = done.texts(&snap);
    let nav = &texts[0].1;
    assert!(nav.contains("  chrome: { title: Site 日本 }"), "{nav}");
    assert!(nav.contains("frame: chrome }"), "{nav}");
    assert!(nav.contains("{ from: frame:chrome, to: home"), "{nav}");
    assert!(nav.contains("    frame:chrome->home menu: { label: Nav.home }"), "{nav}");
}

#[test]
fn a_rename_says_why_not() {
    let ws = made_up();
    let snap = ws.snapshot();
    let index = indexed(&snap);
    let flow = file("edit/flow.yaml");
    let saved = at(&snap, "edit/flow.yaml", "  saved:", 0, 3);
    let run = |path: &str, offset: usize, to: &str| rename(&index, &snap, path, offset, to, &writable);
    // nothing to rename on a title's words
    assert_eq!(run(&flow, at(&snap, "edit/flow.yaml", "Düzenle", 0, 2), "x"), Err(Refusal::NoName));
    // a name of the wrong form, a letter outside ASCII, the expression language's word, the format's own
    assert!(matches!(run(&flow, saved, "Saved"), Err(Refusal::Invalid(w)) if w.contains("is not of the form")));
    assert!(matches!(run(&flow, saved, "kaydı"), Err(Refusal::Invalid(w)) if w.contains("is not of the form")));
    assert!(matches!(run(&flow, saved, "a b"), Err(Refusal::Invalid(w)) if w.contains("` ` in `a b`")));
    assert!(matches!(run(&flow, saved, "null"), Err(Refusal::Invalid(w)) if w.contains("another value")));
    // a catalog key takes any text that stands plainly: Japanese, a colon inside
    let key = at(&snap, "edit/catalog/ja.json", "Edit.save", 0, 0);
    let done = run(&file("edit/catalog/ja.json"), key, "編集.保存:ja").unwrap();
    assert_eq!(done.places.len(), 3, "both locales and the screen");
    assert!(matches!(run(&file("edit/catalog/ja.json"), key, "{x}"), Err(Refusal::Invalid(_))));
    assert!(matches!(run(&file("edit/catalog/ja.json"), key, "x, y"), Err(Refusal::Invalid(_))));
    assert!(matches!(run(&flow, saved, ""), Err(Refusal::Invalid(_))));
    let guard = at(&snap, "edit/flow.yaml", "canSave:", 0, 0);
    assert!(matches!(run(&flow, guard, "state"), Err(Refusal::Invalid(w)) if w.contains("expression")));
    let done = at(&snap, "edit/flow.yaml", "DONE", 0, 0);
    assert!(matches!(run(&flow, done, "FINISHED"), Err(Refusal::Meaning(_))));
    let save = at(&snap, "edit/flow.yaml", "SAVE:", 0, 0);
    assert!(matches!(run(&flow, save, "NAVIGATE"), Err(Refusal::Meaning(_))));
    // taken: the new name is a state of the flow already
    let saving = at(&snap, "edit/flow.yaml", "  saving:", 0, 3);
    let r = run(&flow, saving, "saved");
    let Err(Refusal::Taken(where_)) = r else { panic!("{r:?}") };
    assert_eq!(shown(&snap, &where_), ["/edit/flow.yaml:25:3"]);
    // `saved` is read by an assertion's expression
    let r = run(&flow, saved, "kept");
    let Err(Refusal::InExpression(places)) = r else { panic!("{r:?}") };
    assert_eq!(shown(&snap, &places), ["/edit/flow.yaml:27:37"]);
    // the guard is named alone by a transition: renamed; a context variable read by expressions: refused
    assert!(run(&flow, guard, "maySave").is_ok());
    let opened = at(&snap, "edit/flow.yaml", "opened:", 0, 0);
    assert!(matches!(run(&flow, opened, "shown"), Err(Refusal::InExpression(p)) if p.len() == 3));
    // the same name renames nothing
    assert!(run(&flow, guard, "canSave").unwrap().places.is_empty());
}

#[test]
fn a_generated_file_or_one_the_editor_cannot_write_refuses_it() {
    let ws = made_up();
    let snap = ws.snapshot();
    let index = indexed(&snap);
    // a page the extractor's file gives
    let nav = file("nav/nav.extracted.yaml");
    let list = at(&snap, "nav/nav.extracted.yaml", "list:", 0, 0);
    let Err(Refusal::ReadOnly(places)) = rename(&index, &snap, &nav, list, "items", &writable) else { panic!() };
    assert_eq!(shown(&snap, &places), ["/nav/nav.extracted.yaml:6:3", "/nav/nav.extracted.yaml:8:24"]);
    // `start` is the page the format requires
    let start = at(&snap, "nav/nav.extracted.yaml", "start:", 0, 0);
    assert!(matches!(rename(&index, &snap, &nav, start, "begin", &writable), Err(Refusal::Meaning(_))));
    // a file the editor says it cannot write: the tutorial
    let tutorial = file("edit/tutorial.yaml");
    let read_only = |p: &str| p == tutorial;
    let node = at(&snap, "edit/ui.yaml", "  save:", 0, 2);
    let r = rename(&index, &snap, &file("edit/ui.yaml"), node, "store", &read_only);
    let Err(Refusal::ReadOnly(places)) = r else { panic!("{r:?}") };
    assert_eq!(shown(&snap, &places), ["/edit/tutorial.yaml:7:12"]);
    assert!(prepare(&index, &snap, &file("edit/ui.yaml"), node, &read_only).is_err());
    // the node renamed where the tutorial may be written: the screens, the needs' evidence, the tutorial, the binding
    let done = rename(&index, &snap, &file("edit/ui.yaml"), node, "store", &writable).unwrap();
    assert_eq!(
        shown(&snap, &done.places),
        ["/edit/binding.yaml:13:3", "/edit/needs.yaml:9:15", "/edit/tutorial.yaml:7:12", "/edit/ui.yaml:11:3"]
    );
}

#[test]
fn a_name_written_with_an_escape_is_not_rewritten() {
    let mut ws = made_up();
    let flow = file("edit/flow.yaml");
    ws.open(&flow, FLOW.replace("on: { DONE: saved,", "on: { DONE: \"s\\x61ved\","), 1);
    let snap = ws.snapshot();
    let index = indexed(&snap);
    let saved = at(&snap, "edit/flow.yaml", "  saved:", 0, 3);
    let r = rename(&index, &snap, &flow, saved, "kept", &writable);
    // the assertion's expression refuses it first; without it, the escaped target does
    assert!(matches!(r, Err(Refusal::InExpression(_))), "{r:?}");
    let text = FLOW.replace("on: { DONE: saved,", "on: { DONE: \"s\\x61ved\",").replace("state == 'saved' and ", "");
    ws.open(&flow, text, 2);
    let snap = ws.snapshot();
    let index = indexed(&snap);
    let r = rename(&index, &snap, &flow, saved, "kept", &writable);
    let Err(Refusal::NotPlain(places)) = r else { panic!("{r:?}") };
    assert_eq!(shown(&snap, &places), ["/edit/flow.yaml:24:17"]);
}

#[test]
fn the_places_are_right_after_turkish_and_japanese_text() {
    let ws = made_up();
    let snap = ws.snapshot();
    let index = indexed(&snap);
    // the flow's SAVE line holds 日本語 ğ before `saving`
    let flow = file("edit/flow.yaml");
    let pos = Position::new(19, 38); // inside `saving` after `say: "日本語 ğ", target: `, in UTF-16 units
    let offset = offset_in(&snap, &flow, pos, Encoding::Utf16).unwrap();
    let (place, kind, name) = prepare(&index, &snap, &flow, offset, &writable).unwrap();
    assert_eq!((kind, name.as_str()), (Kind::State, "saving"));
    for enc in [Encoding::Utf16, Encoding::Utf8, Encoding::Utf32] {
        let r = place.range_in(&snap, enc).unwrap();
        let text = snap.text(&flow).unwrap();
        let bytes = delurio_lang::pos::LineIndex::new(&text).bytes(&text, r, enc);
        assert_eq!(&text[bytes], "saving", "{enc:?}");
    }
    assert_eq!(place.range_in(&snap, Encoding::Utf16).unwrap().start, Position::new(19, 36));
    assert_eq!(place.range_in(&snap, Encoding::Utf8).unwrap().start, Position::new(19, 43));
}

/// a new name of a kind no graph of the examples gives
fn fresh(kind: Kind) -> &'static str {
    match kind {
        Kind::Flow | Kind::Domain | Kind::Nav => "zz.renamed",
        Kind::Event => "ZZ_RENAMED",
        Kind::CatalogKey => "Zz.renamed",
        Kind::Entity => "ZzRenamed",
        Kind::Invariant => "zz-renamed",
        _ => "zzRenamed",
    }
}

/// every name the index gives in a workspace renamed, written, and renamed back: the same bytes in every file, and
/// as many places named the new way as the old; by kind, how many were renamed and why the others were not
fn round_trips(root: &str) -> BTreeMap<String, usize> {
    let base = Workspace::on_disk(root);
    let snap = base.snapshot();
    let index = indexed(&snap);
    let mut said: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen = std::collections::HashSet::new();
    for (path, s) in index.all() {
        if s.role != Role::Definition || !seen.insert((s.kind, s.name.clone(), index.home(&s.scope, s.kind))) {
            continue;
        }
        let to = fresh(s.kind);
        let r = rename(&index, &snap, path, s.bytes.start, to, &writable);
        let done = match r {
            Ok(done) => done,
            Err(why) => {
                let word = match why {
                    Refusal::InExpression(_) => "in an expression",
                    Refusal::ReadOnly(_) => "read-only",
                    Refusal::NotPlain(_) => "not plain",
                    Refusal::Taken(_) => "taken",
                    Refusal::Meaning(_) => "meaning",
                    Refusal::Invalid(w) => panic!("{path}: {s:?} to {to}: {w}"),
                    Refusal::NoName => panic!("{path}: {s:?}: no name"),
                };
                *said.entry(format!("{} {word}", s.kind.as_str())).or_default() += 1;
                continue;
            }
        };
        *said.entry(format!("{} renamed", s.kind.as_str())).or_default() += 1;
        let before = index.references(s, true).len();
        assert_eq!(done.places.len(), before, "{path}: {s:?}");
        let mut ws = Workspace::on_disk(root);
        let texts = done.texts(&snap);
        let changed: Vec<String> = texts.iter().map(|(p, _)| p.clone()).collect();
        for (p, text) in texts {
            ws.open(&p, text, 1);
        }
        let new_snap = ws.snapshot();
        // the index read again where the rename wrote, as a server does on the edit
        let mut new_index = index.clone();
        let mut t0 = T0::new();
        for p in &changed {
            new_index.set(p, t0.symbols(&new_snap, p));
        }
        // the definition moved by what the places before it in its file grew or shrank
        let earlier = done.places.iter().filter(|l| l.path == path && l.bytes.start < s.bytes.start).count();
        let start = (s.bytes.start as isize + earlier as isize * (to.len() as isize - s.name.len() as isize)) as usize;
        let renamed = new_index.at(path, start).unwrap_or_else(|| panic!("{path}: {s:?} renamed is gone"));
        assert_eq!(&*renamed.name, to, "{path}: {s:?}");
        assert_eq!(new_index.references(renamed, true).len(), before, "{path}: {s:?}");
        let back = rename(&new_index, &new_snap, path, start, &s.name, &writable)
            .unwrap_or_else(|e| panic!("{path}: {s:?} back: {e:?}"));
        for (p, text) in back.texts(&new_snap) {
            assert_eq!(text, *snap.text(&p).unwrap(), "{path}: {s:?}: {p} renamed back");
        }
    }
    said
}

#[test]
fn every_name_of_the_examples_renamed_and_back_gives_the_same_bytes() {
    let root = normalize(&format!("{}/../../examples", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string();
    let said = round_trips(&root);
    eprintln!("{said:#?}");
    assert!(said.get("state renamed").is_some_and(|n| *n > 20), "{said:#?}");
    assert!(said.get("flow renamed").is_some_and(|n| *n >= 5), "{said:#?}");
}

/// by hand, on delurio's graphs: `DELURIO_RENAME_ROOT=~/delurio/graphs cargo test --release -p delurio-lang --test
/// rename -- --ignored --nocapture`
#[test]
#[ignore]
fn every_name_of_delurio_graphs_renamed_and_back_gives_the_same_bytes() {
    let Ok(root) = std::env::var("DELURIO_RENAME_ROOT") else { return };
    let root = normalize(&root).trim_end_matches('/').to_string();
    let started = std::time::Instant::now();
    let said = round_trips(&root);
    eprintln!("{said:#?}\nin {:?}", started.elapsed());
}
