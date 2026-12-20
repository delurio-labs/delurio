// Completion: at a caret in a buffer as it is being typed, the ids in scope, the keys and values the schema allows,
// catalog keys with their words and WAI-ARIA roles with their category, each replacing the word at the caret. On a
// made-up flow whose lines hold Turkish and Japanese (a state named düzenliyor, a catalog key 日本.保存, words in
// ğ ş ı İ and 日本語 before the caret on its line), with its screens, two catalogs, needs, a tutorial, a binding, its
// domain in a folder beside it and a nav; and on the CLI's examples, a key and a value typed at every key of every file.

use std::sync::Arc;

use delurio_core::nodepath::normalize;
use delurio_core::sources::{Disk, Overlay};
use delurio_lang::complete::{Completion, What, complete, describe};
use delurio_lang::index::{Index, Kind};
use delurio_lang::pos::{Encoding, LineIndex, Position, Range};
use delurio_lang::t0::T0;
use delurio_lang::workspace::Workspace;

const ROOT: &str = "/delurio-lang-complete-test/ağaç 日本";

/// where the caret is in a text written for a test
const CARET: char = '‸';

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
    on: { DONE: saved, FAIL: düzenliyor }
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
    in: [düzenliyor]
  working: { type: status, role: status, text: { labelledBy: page }, in: [saving] }
edges:
  - { triggers: [save, saving] }
";

const TR: &str =
    "{\n  \"Edit.body\": \"Metin ğ ş ı İ\",\n  \"Edit.save\": \"Kaydet\",\n  \"日本.保存\": \"Kaydet 日本\"\n}\n";
const JA: &str = "{\n  \"Edit.body\": \"本文\",\n  \"Edit.save\": \"保存\",\n  \"日本.保存\": \"保存\"\n}\n";

const DOMAIN: &str = "schema: delurio-graph/0
kind: domain
id: demo.api
entities:
  Note: { fields: { id: { type: string }, body: { type: string }, başlık: { type: string } } }
  Owner: { fields: { id: { type: string } } }
actions:
  saveNote: { route: \"PUT /notlar/{id}\", title: Kaydeder 日本, result: { returns: Note } }
  dropNote: { route: \"DELETE /notlar/{id}\", title: Siler }
policies:
  - { actor: owner, do: [saveNote], read: [Note], write: [Note] }
";

const NAV: &str = "schema: delurio-graph/0
kind: nav
id: demo.nav
frames:
  site: { title: Site 日本 }
pages:
  home: { route: /, title: Nav.home, frame: site }
  notes: { route: /notlar, title: Notlar, frame: site }
entries:
  - { from: frame:site, to: home, how: menu, label: Ana sayfa }
";

const NAV_TR: &str = "{\n  \"Nav.home\": \"Ana sayfa ğ\",\n  \"Nav.notes\": \"Notlar\"\n}\n";

const NEEDS: &str = "schema: delurio-graph/0
kind: needs
id: demo.edit
needs:
  - id: saves
    need: Kaydeder ğ 日本
    evidence:
      - state: saved
";

const TUTORIAL: &str = "schema: delurio-graph/0
kind: tutorial
id: demo.edit.tutorial
flow: demo.edit
steps:
  - show: düzenliyor
    say: Notu düzenleyin 日本語
    press: save
  - end: saved
";

const BINDING: &str = "schema: delurio-graph/0
kind: binding
flow: .
apps: { app: http://localhost:3000 }
nodes:
  save: { role: button, name: Kaydet }
";

fn file(rel: &str) -> String {
    format!("{ROOT}/{rel}")
}

/// a workspace over the made-up graphs, in memory
fn made_up() -> Workspace {
    let mut disk = Overlay::new(Arc::new(Disk));
    for (rel, text) in [
        ("edit/flow.yaml", FLOW),
        ("edit/ui.yaml", UI),
        ("edit/catalog/tr.json", TR),
        ("edit/catalog/ja.json", JA),
        ("edit/needs.yaml", NEEDS),
        ("edit/binding.yaml", BINDING),
        ("edit/tutorial.yaml", TUTORIAL),
        ("api/domain.yaml", DOMAIN),
        ("nav/nav.yaml", NAV),
        ("nav/catalog/tr.json", NAV_TR),
    ] {
        disk.put(&file(rel), text);
    }
    Workspace::new(ROOT, Arc::new(disk))
}

/// what is offered at the caret of a buffer opened over the workspace's file, and the buffer's text
fn at(rel: &str, with_caret: &str) -> (Option<Completion>, String) {
    let offset = with_caret.find(CARET).expect("a caret");
    let text = with_caret.replacen(CARET, "", 1);
    let mut ws = made_up();
    let path = file(rel);
    ws.open(&path, text.clone(), 1);
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    (complete(&index, &mut t0, &snap, &path, offset), text)
}

/// the file's text with one line given again: the first line that holds `line`'s text before the caret, cut at its
/// first `‸`-free part, is replaced; or `line` put after the line `after`
fn edit(base: &str, find: &str, line: &str) -> String {
    assert!(base.contains(find), "{find:?} in the text");
    base.replacen(find, line, 1)
}

fn labels(c: &Completion) -> Vec<&str> {
    c.items.iter().map(|i| i.label.as_str()).collect()
}

/// the labels offered, and the word they replace
fn offered(rel: &str, with_caret: &str) -> (Vec<String>, String) {
    let (c, text) = at(rel, with_caret);
    let c = c.unwrap_or_else(|| panic!("something offered at {with_caret:?}"));
    (labels(&c).iter().map(|s| s.to_string()).collect(), text[c.bytes.clone()].to_string())
}

#[test]
fn a_name_named_is_offered_from_the_names_given_in_its_namespace() {
    // a target, on a line with Japanese and Turkish words before it: the flow's states, the typed ones first
    let flow = edit(FLOW, "target: saving,", "target: sa‸ving,");
    let (got, word) = offered("edit/flow.yaml", &flow);
    assert_eq!(word, "saving");
    assert_eq!(got, ["saving", "saved"]);
    // nothing typed: every state, as the flow gives them
    let flow = edit(FLOW, "initial: düzenliyor", "initial: ‸");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["düzenliyor", "saving", "saved"]);
    // a state's name in Turkish, typed in part
    let flow = edit(FLOW, "initial: düzenliyor", "initial: düz‸");
    let (got, word) = offered("edit/flow.yaml", &flow);
    assert_eq!((got, word.as_str()), (vec!["düzenliyor".to_string()], "düz"));
    // an action of the domain the flow names, from the domain's folder
    let flow = edit(FLOW, "invoke: { action: saveNote }", "invoke: { action: ‸ }");
    let (c, _) = at("edit/flow.yaml", &flow);
    let c = c.expect("offered");
    assert_eq!(labels(&c), ["saveNote", "dropNote"]);
    assert_eq!(c.items[0].what, What::Id(Kind::Action));
    assert_eq!(c.items[0].detail.as_deref(), Some("action · in domain.yaml"));
    // an effect in a list, in a flow collection
    let flow = edit(FLOW, "effect: [open] }\n      OPEN", "effect: [op‸] }\n      OPEN");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["open"]);
    // the screens: an event a node sends, the states it is shown in, a node a node is labelled by
    let ui = edit(UI, "emits: SAVE", "emits: ‸");
    assert_eq!(offered("edit/ui.yaml", &ui).0, ["SAVE", "OPEN", "DONE", "FAIL"]);
    let ui = edit(UI, "in: [düzenliyor]\n  working", "in: [düzenliyor, s‸]\n  working");
    assert_eq!(offered("edit/ui.yaml", &ui).0, ["saving", "saved"]);
    let ui = edit(UI, "labelledBy: page", "labelledBy: ‸");
    assert_eq!(offered("edit/ui.yaml", &ui).0, ["page", "body", "save", "working"]);
    // an edge's node may be the dialog's opener
    let ui = edit(UI, "triggers: [save, saving]", "returnsFocus: [page, op‸]");
    assert_eq!(offered("edit/ui.yaml", &ui).0, ["opener"]);
    // a need's evidence: a state of the flow beside it
    let needs = edit(NEEDS, "- state: saved", "- state: ‸");
    assert_eq!(offered("edit/needs.yaml", &needs).0, ["düzenliyor", "saving", "saved"]);
    // a nav: the pages and the frames an entry comes from, and after `frame:` the frames alone
    let nav = edit(NAV, "from: frame:site", "from: ‸");
    assert_eq!(offered("nav/nav.yaml", &nav).0, ["home", "notes", "frame:site"]);
    let nav = edit(NAV, "from: frame:site", "from: frame:s‸");
    let (got, word) = offered("nav/nav.yaml", &nav);
    assert_eq!((got, word.as_str()), (vec!["site".to_string()], "s"));
    // a node's `holds`: an entity of the domain, then its fields
    let ui = edit(UI, "holds: Note.body", "holds: No‸");
    let (c, _) = at("edit/ui.yaml", &ui);
    let c = c.expect("offered");
    assert_eq!(labels(&c), ["Note"]);
    assert_eq!(c.items[0].insert, "Note.");
    let ui = edit(UI, "holds: Note.body", "holds: Note.b‸");
    assert_eq!(offered("edit/ui.yaml", &ui).0, ["Note.body", "Note.başlık"]);
}

#[test]
fn a_binding_is_offered_the_names_of_the_flow_it_binds() {
    let binding = |rest: &str| format!("{}{rest}", BINDING.replace("flow: .", "flow: demo.edit"));
    // its states, wherever the binding is; its nodes
    let (states, _) = offered("edit/binding.yaml", &binding("states:\n  s‸: {}\n"));
    assert_eq!(states, ["saving", "saved"]);
    let beside_save = binding("").replace("Kaydet }\n", "Kaydet }\n  ‸: {}\n");
    let (nodes, _) = offered("edit/binding.yaml", &beside_save);
    assert!(!nodes.contains(&"save".to_string()) && nodes.contains(&"body".to_string()), "{nodes:?}");
    // `effects` is by effect, or by the action a state invokes: both, the domain's actions from the flow's domain
    let (effects, _) = offered("edit/binding.yaml", &binding("effects:\n  ‸: []\n"));
    assert_eq!(effects, ["open", "saveNote", "dropNote"]);
}

#[test]
fn a_name_given_is_offered_from_the_names_named_that_nothing_gives_yet() {
    // a transition goes to `reviewing`, which no state gives: a new key of `states` offers it, and none it has
    let flow = edit(FLOW, "OPEN: [{ target: düzenliyor,", "OPEN: [{ target: reviewing,");
    let flow = edit(&flow, "  saved: { type: final }\n", "  saved: { type: final }\n  ‸\n");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["reviewing"]);
    // a new key of a state's `on`, in a flow map: the events of the flow and its screens it does not handle
    let flow = edit(FLOW, "on: { DONE: saved, FAIL: düzenliyor }", "on: { DONE: saved, ‸ }");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["SAVE", "OPEN"]);
    // a guard named by a transition and given nowhere; not a context variable's name
    let flow = edit(FLOW, "guard: canSave,", "guard: mayClose,");
    let flow = edit(&flow, "guards:\n", "guards:\n  ‸\n");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["mayClose"]);
    // a catalog: the keys the screens name that this locale does not give
    let ja = edit(JA, "  \"日本.保存\": \"保存\"\n", "  \"日本.保存\": \"保存\",\n  \"‸\"\n");
    let ui_names = edit(UI, "oneOf: [Edit.save, 日本.保存]", "oneOf: [Edit.save, 日本.保存, Edit.cancel]");
    let mut ws = made_up();
    ws.open(&file("edit/ui.yaml"), ui_names, 1);
    let offset = ja.find(CARET).expect("a caret");
    let text = ja.replacen(CARET, "", 1);
    let path = file("edit/catalog/ja.json");
    ws.open(&path, text, 1);
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    let c = complete(&index, &mut t0, &snap, &path, offset).expect("offered");
    assert_eq!(labels(&c), ["Edit.cancel"]);
}

#[test]
fn inside_an_expression_the_guards_and_variables_then_the_states_in_quotes() {
    let flow = edit(FLOW, "guard: \"not opened\"", "guard: \"not op‸\"");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["opened"]);
    let flow = edit(FLOW, "guard: \"not opened\"", "guard: \"not ‸\"");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["açık", "opened", "canSave"]);
    // the states in a list `state` is in, and the one it is compared with
    let flow = edit(FLOW, "'düzenliyor', 'saving']", "'düzenliyor', 'sa‸']");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["saving", "saved"]);
    let flow = edit(FLOW, "never: \"state == 'saved'", "never: \"state == 'd‸'");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["düzenliyor", "saved"]);
    // a string compared with something else is no state
    let flow = edit(FLOW, "never: \"state == 'saved'", "never: \"opened == '‸'");
    assert_eq!(offered("edit/flow.yaml", &flow).0, Vec::<String>::new());
    // a node's `when` reads the flow's names
    let ui = edit(UI, "    emits: SAVE\n", "    emits: SAVE\n    when: \"açık and o‸\"\n");
    assert_eq!(offered("edit/ui.yaml", &ui).0, ["opened"]);
}

#[test]
fn the_keys_the_schema_allows_where_the_caret_is_but_the_ones_there() {
    // a state's keys, on a line of its own under it
    let flow = edit(FLOW, "  saving:\n    invoke:", "  saving:\n    ‸\n    invoke:");
    let (c, _) = at("edit/flow.yaml", &flow);
    let c = c.expect("offered");
    let got = labels(&c);
    for k in ["title", "description", "always", "type"] {
        assert!(got.contains(&k), "{k} in {got:?}");
    }
    for k in ["invoke", "on"] {
        assert!(!got.contains(&k), "{k} is there already: {got:?}");
    }
    let title = c.items.iter().find(|i| i.label == "title").expect("title");
    assert_eq!((title.what, title.insert.as_str()), (What::Key, "title: "));
    assert!(title.documentation.as_deref().is_some_and(|d| !d.is_empty()));
    // typed in part, in Turkish words' company: the keys that start so first
    let flow = edit(FLOW, "    title: Düzenle ğ ş ı İ\n", "    title: Düzenle ğ ş ı İ\n    de‸\n");
    let (got, word) = offered("edit/flow.yaml", &flow);
    assert_eq!(word, "de");
    assert_eq!(got.first().map(String::as_str), Some("description"));
    // a node's keys hang on what it is: a field that names its native control has no role and no initialFocus
    let ui = edit(UI, "  working:", "  when: { type: field, native: date, ‸ }\n  working:");
    let got = offered("edit/ui.yaml", &ui).0;
    for k in ["name", "in", "value", "readOnlyIn"] {
        assert!(got.iter().any(|g| g == k), "{k} in {got:?}");
    }
    for k in ["role", "initialFocus", "type", "native", "checked"] {
        assert!(!got.iter().any(|g| g == k), "{k} not in {got:?}");
    }
    // a page may have initialFocus
    let ui = edit(UI, "  working:", "  when: { type: page, ini‸ }\n  working:");
    assert_eq!(offered("edit/ui.yaml", &ui).0.first().map(String::as_str), Some("initialFocus"));
    // a key with a map for its value goes on its own line, with the colon alone
    let ui = edit(UI, "  save:\n    type: action\n", "  save:\n    type: action\n    tone‸\n");
    let (c, _) = at("edit/ui.yaml", &ui);
    let tone = c.expect("offered").items.into_iter().find(|i| i.label == "tone").expect("tone");
    assert!(tone.insert == "tone: " || tone.insert == "tone:", "{tone:?}");
    // a top-level key at the left edge, below a split value: the file's keys but the ones it has
    let flow = edit(FLOW, "  saved: { type: final }\n", "  saved: { type: final }\nsu‸\n");
    let got = offered("edit/flow.yaml", &flow).0;
    assert_eq!(got.first().map(String::as_str), Some("summary"));
    assert!(!got.iter().any(|g| g == "states" || g == "title"), "{got:?}");
    // a list's item that is a map: the first key of a new need
    let needs = edit(NEEDS, "      - state: saved\n", "      - state: saved\n  - ‸\n");
    let (c, _) = at("edit/needs.yaml", &needs);
    let c = c.expect("offered");
    let id = c.items.iter().find(|i| i.label == "id").expect("id");
    assert_eq!((id.what, id.insert.as_str()), (What::Key, "id: "));
}

#[test]
fn the_values_the_schema_allows_the_catalog_keys_and_the_aria_roles() {
    // an enum
    let ui = edit(UI, "    type: action\n", "    type: ‸\n");
    let got = offered("edit/ui.yaml", &ui).0;
    assert_eq!(got, ["page", "text", "action", "field", "list", "status", "alert"]);
    // true and false
    let ui = edit(UI, "  working: { type: status,", "  working: { modal: ‸, type: status,");
    assert_eq!(offered("edit/ui.yaml", &ui).0, ["true", "false"]);
    // a catalog key, with its words in the first locale; one in Japanese
    let ui = edit(UI, "text: { key: Edit.body }", "text: { key: Ed‸ }");
    let (c, _) = at("edit/ui.yaml", &ui);
    let c = c.expect("offered");
    assert_eq!(labels(&c), ["Edit.body", "Edit.save"]);
    assert_eq!(c.items[0].what, What::Id(Kind::CatalogKey));
    // the words of the catalog the ui names, Turkish
    assert_eq!(c.items[0].detail.as_deref(), Some("catalog key · tr: Metin ğ ş ı İ"));
    let mut ws = made_up();
    ws.open(&file("edit/catalog/ja.json"), JA.replace("{\n", "{\n  \"Edit.yalnız\": \"日本だけ\",\n"), 1);
    let ui = edit(UI, "text: { key: Edit.body }", "text: { key: Edit.yal‸ }");
    let offset = ui.find(CARET).expect("a caret");
    let path = file("edit/ui.yaml");
    ws.open(&path, ui.replacen(CARET, "", 1), 1);
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    let c = complete(&index, &mut t0, &snap, &path, offset).expect("offered");
    assert_eq!(labels(&c), ["Edit.yalnız"]);
    assert_eq!(c.items[0].detail.as_deref(), Some("catalog key · ja: 日本だけ"));
    let ui = edit(UI, "oneOf: [Edit.save, 日本.保存]", "oneOf: [Edit.save, 日本‸]");
    let (got, word) = offered("edit/ui.yaml", &ui);
    assert_eq!((got, word.as_str()), (vec!["日本.保存".to_string()], "日本"));
    // a nav page's title may be a catalog key of the nav
    let nav = edit(NAV, "title: Notlar,", "title: Nav.‸,");
    assert_eq!(offered("nav/nav.yaml", &nav).0, ["Nav.home", "Nav.notes"]);
    // role: the WAI-ARIA roles, with their category, the ones typed first
    let ui = edit(UI, "    role: button\n", "    role: b‸\n");
    let (c, _) = at("edit/ui.yaml", &ui);
    let c = c.expect("offered");
    assert_eq!(labels(&c)[..3], ["banner", "blockquote", "button"]);
    let button = &c.items[2];
    assert_eq!((button.what, button.detail.as_deref()), (What::Role, Some("widget role")));
    let ui = edit(UI, "    role: button\n", "    role: ‸\n");
    let got = offered("edit/ui.yaml", &ui).0;
    assert_eq!(got.len(), 82, "the 82 roles of ui.schema.json");
    // a binding's role is a string its schema does not list: the roles a node may expose
    let binding = edit(BINDING, "role: button", "role: dia‸");
    assert_eq!(offered("edit/binding.yaml", &binding).0[..2], ["dialog", "alertdialog"]);
}

#[test]
fn the_word_replaced_is_where_the_client_counts_it_on_lines_of_turkish_and_japanese() {
    // `say: "日本語 ğ", target: sa‸ving`: the word's range in UTF-16 and UTF-8, past the line's Japanese
    let flow = edit(FLOW, "target: saving,", "target: sa‸ving,");
    let (c, text) = at("edit/flow.yaml", &flow);
    let c = c.expect("offered");
    let lines = LineIndex::new(&text);
    let line = text[..c.bytes.start].matches('\n').count() as u32;
    let prefix = &text[text[..c.bytes.start].rfind('\n').map_or(0, |i| i + 1)..c.bytes.start];
    let utf16 = prefix.encode_utf16().count() as u32;
    let want = Range::new(Position::new(line, utf16), Position::new(line, utf16 + 6));
    assert_eq!(lines.range(&text, c.bytes.clone(), Encoding::Utf16), want);
    let utf8 = prefix.len() as u32;
    let want = Range::new(Position::new(line, utf8), Position::new(line, utf8 + 6));
    assert_eq!(lines.range(&text, c.bytes.clone(), Encoding::Utf8), want);
    assert!(utf8 > utf16, "the line's Japanese and Turkish count apart");
    // a caret inside a Turkish name, after its ü: the whole name is replaced
    let flow = edit(FLOW, "initial: düzenliyor", "initial: dü‸zenliyor");
    let (got, word) = offered("edit/flow.yaml", &flow);
    assert_eq!((got, word.as_str()), (vec!["düzenliyor".to_string()], "düzenliyor"));
    // a comment says nothing; nor does a title's word
    let flow = edit(FLOW, "title: Düzenle 日本語", "title: Düzenle 日本語 # ğ ‸");
    assert!(at("edit/flow.yaml", &flow).0.is_none());
    let flow = edit(FLOW, "title: Düzenle 日本語", "title: Düzenle 日本‸語");
    assert!(at("edit/flow.yaml", &flow).0.is_none_or(|c| c.items.is_empty()));
}

#[test]
fn an_id_is_said_in_full_where_it_is_given() {
    let flow = edit(FLOW, "invoke: { action: saveNote }", "invoke: { action: sa‸ }");
    let offset = flow.find(CARET).expect("a caret");
    let text = flow.replacen(CARET, "", 1);
    let mut ws = made_up();
    let path = file("edit/flow.yaml");
    ws.open(&path, text, 1);
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    let c = complete(&index, &mut t0, &snap, &path, offset).expect("offered");
    let said = describe(&index, &mut t0, &snap, &c.items[0]).expect("described");
    assert!(said.contains("saveNote") && said.contains("PUT /notlar/{id}") && said.contains("owner"), "{said}");
}

fn examples() -> String {
    normalize(&format!("{}/../../examples", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string()
}

/// every file under a folder completion may be asked in
fn files_under(root: &str) -> Vec<String> {
    let mut files = Vec::new();
    let mut todo = vec![std::path::PathBuf::from(root)];
    while let Some(dir) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if name != "node_modules" && !name.starts_with('.') && name != "viz" {
                    todo.push(p);
                }
            } else if name.ends_with(".yaml") {
                files.push(p.to_string_lossy().into_owned());
            }
        }
    }
    files.sort();
    files
}

/// At every value a key of a file gives that the index reads as a name alone, the name is among the ones offered
/// there; with every value's word typed in part. On the CLI's examples, and by hand on another folder
/// (DELURIO_COMPLETE_ROOT=~/delurio/graphs).
fn each_name_is_offered_where_it_stands(root: &str) -> (usize, usize, Vec<(std::time::Duration, String)>) {
    use delurio_lang::index::Role;
    let snap = Workspace::on_disk(root).snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    let (mut asked, mut missed, mut took) = (0, Vec::new(), Vec::new());
    let files: Vec<String> = files_under(root).into_iter().filter(|f| !index.file(f).is_empty()).collect();
    for f in &files {
        let text = snap.text(f).expect("the file");
        let names: Vec<_> = index
            .file(f)
            .iter()
            .filter(|s| s.role == Role::Reference && !index.resolve(s).is_empty())
            .filter(|s| text.get(s.bytes.clone()) == Some(&*s.name))
            .cloned()
            .collect();
        for s in names {
            // the caret after the name's first letter
            let first = s.name.chars().next().map_or(0, char::len_utf8);
            let offset = s.bytes.start + first;
            asked += 1;
            let started = std::time::Instant::now();
            let found = complete(&index, &mut t0, &snap, f, offset);
            took.push((started.elapsed(), format!("{f}:{} {}", s.bytes.start, s.name)));
            let ok = found.as_ref().is_some_and(|c| {
                c.bytes == s.bytes && c.items.iter().any(|i| i.label == *s.name && i.insert == *s.name)
            });
            if !ok {
                missed.push(format!("{f}:{}: {:?} {} ({:?})", s.bytes.start, s.kind, s.name, found.map(|c| c.bytes)));
            }
        }
    }
    assert!(missed.is_empty(), "{} of {asked} not offered:\n{}", missed.len(), missed.join("\n"));
    (files.len(), asked, took)
}

#[test]
fn on_the_examples_each_name_is_offered_where_it_stands() {
    let (files, asked, _) = each_name_is_offered_where_it_stands(&examples());
    assert!(files > 10 && asked > 300, "{files} files, {asked} names");
}

#[test]
#[ignore = "by hand: DELURIO_COMPLETE_ROOT=<folder of graphs>"]
fn on_a_folder_each_name_is_offered_where_it_stands() {
    let root = std::env::var("DELURIO_COMPLETE_ROOT").expect("DELURIO_COMPLETE_ROOT");
    let started = std::time::Instant::now();
    let (files, asked, mut took) = each_name_is_offered_where_it_stands(&normalize(&root));
    eprintln!("{files} files, {asked} names, each offered where it stands, in {:?}", started.elapsed());
    took.sort();
    let at = |q: f64| took[((took.len() as f64 * q) as usize).min(took.len() - 1)].0;
    eprintln!("a completion: p50 {:?}, p95 {:?}, p99 {:?}, max {:?}", at(0.5), at(0.95), at(0.99), at(1.0));
    for (t, place) in took.iter().rev().take(5) {
        eprintln!("  {t:?} {place}");
    }
}

/// every name a schema gives under a `properties`
fn property_names(kind: delurio_core::schemas::SchemaKind) -> std::collections::HashSet<String> {
    use delurio_core::js::Value;
    fn walk(v: &Value, out: &mut std::collections::HashSet<String>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o.iter() {
                    if k == "properties"
                        && let Value::Object(ps) = x
                    {
                        out.extend(ps.keys().cloned());
                    }
                    walk(x, out);
                }
            }
            Value::Array(xs) => xs.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = std::collections::HashSet::new();
    walk(delurio_core::schemas::root(kind), &mut out);
    out
}

/// every key of a text, and every scalar value of one word, at their bytes: (byte, text, whether a key)
fn places_in(text: &str) -> Vec<(usize, String, bool)> {
    use delurio_core::js::{Value, byte_at16, to_js_string};
    use delurio_core::yaml::{self, Node};
    fn walk(node: &Node, text: &str, out: &mut Vec<(usize, String, bool)>) {
        let source = |r: [usize; 3]| {
            let (a, b) = (byte_at16(text, r[0]).min(text.len()), byte_at16(text, r[1]).min(text.len()));
            (a, text.get(a..b).unwrap_or_default())
        };
        match node {
            Node::Map(m) => {
                for pair in &m.items {
                    if let Some(Node::Scalar(k)) = &pair.key {
                        let (at, src) = source(k.range);
                        if src == pair.key_string() && !src.is_empty() {
                            out.push((at, src.to_string(), true));
                        }
                    }
                    if let Some(v) = &pair.value {
                        walk(v, text, out);
                    }
                }
            }
            Node::Seq(s) => s.items.iter().for_each(|i| walk(i, text, out)),
            Node::Scalar(s) if matches!(s.value, Value::String(_) | Value::Bool(_)) => {
                let (at, src) = source(s.range);
                let v = to_js_string(&s.value);
                if src == v && !v.is_empty() && !v.contains(char::is_whitespace) {
                    out.push((at, v, false));
                }
            }
            _ => {}
        }
    }
    let parsed = yaml::parse_document(text);
    let mut out = Vec::new();
    if let Some(n) = &parsed.doc.contents {
        walk(n, text, &mut out);
    }
    out
}

/// At every key of every file where the schema offers keys, the key is among them, as it is written (a colon follows
/// it); at every value of one word where the schema offers values (an enum, true or false, a role), the value is
/// among them. The files are valid, so a key the schema forbids there (an `if` read wrong) would show here.
fn each_key_and_value_is_allowed_where_it_stands(root: &str) -> (usize, usize) {
    let snap = Workspace::on_disk(root).snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    let (mut asked, mut missed) = (0, Vec::new());
    let files = files_under(root);
    for f in &files {
        let text = snap.text(f).expect("the file");
        // the keys the file's schema names anywhere: one it does not name (a key of a map it leaves open, such as a
        // step's `response`) is not one completion can offer
        let named = snap.reading(|| delurio_core::schemas::schema_kind_of(f)).map(property_names).unwrap_or_default();
        for (at, word, key) in places_in(&text) {
            if key && !named.contains(&word) {
                continue;
            }
            let first = word.chars().next().map_or(0, char::len_utf8);
            let Some(c) = complete(&index, &mut t0, &snap, f, at + first) else { continue };
            let from_schema: Vec<_> = c
                .items
                .iter()
                .filter(|i| if key { i.what == What::Key } else { matches!(i.what, What::Value | What::Role) })
                .collect();
            // a place whose schema allows any string or number beside true and false offers those two alone
            let open = !key && from_schema.iter().all(|i| i.label == "true" || i.label == "false");
            if from_schema.is_empty() || open && word != "true" && word != "false" {
                continue;
            }
            asked += 1;
            let ok = c.bytes == (at..at + word.len())
                && c.items.iter().any(|i| i.label == word && (!key || i.what != What::Key || i.insert == word));
            if !ok {
                let labels: Vec<&str> = from_schema.iter().map(|i| i.label.as_str()).take(12).collect();
                missed.push(format!("{f}:{at}: {} {word:?} not among {labels:?}", if key { "key" } else { "value" }));
            }
        }
    }
    assert!(missed.is_empty(), "{} of {asked} not offered:\n{}", missed.len(), missed.join("\n"));
    (files.len(), asked)
}

#[test]
fn on_the_examples_each_key_and_value_is_allowed_where_it_stands() {
    let (files, asked) = each_key_and_value_is_allowed_where_it_stands(&examples());
    assert!(files > 10 && asked > 500, "{files} files, {asked} places");
}

#[test]
#[ignore = "by hand: DELURIO_COMPLETE_ROOT=<folder of graphs>"]
fn on_a_folder_each_key_and_value_is_allowed_where_it_stands() {
    let root = std::env::var("DELURIO_COMPLETE_ROOT").expect("DELURIO_COMPLETE_ROOT");
    let started = std::time::Instant::now();
    let (files, asked) = each_key_and_value_is_allowed_where_it_stands(&normalize(&root));
    eprintln!("{files} files, {asked} keys and values, each allowed where it stands, in {:?}", started.elapsed());
}

#[test]
fn what_is_typed_is_matched_case_aside_in_turkish_and_japanese_and_on_any_line_ending() {
    // upper case typed finds a lower-case name; Turkish letters fold as Unicode folds them
    let flow = edit(FLOW, "guard: \"not opened\"", "guard: \"not AÇ‸\"");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["açık"]);
    let flow = edit(FLOW, "initial: düzenliyor", "initial: DÜZ‸");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["düzenliyor"]);
    // a caret inside a character's bytes counts from the character's start
    let flow = edit(FLOW, "initial: düzenliyor", "initial: d‸");
    let at = flow.find(CARET).expect("a caret");
    let text = flow.replacen(CARET, "", 1);
    let mut ws = made_up();
    let path = file("edit/flow.yaml");
    ws.open(&path, text.replacen("initial: d", "initial: dü", 1), 1);
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    // `ü` is two bytes: an offset between them
    let c = complete(&index, &mut t0, &snap, &path, at + 2).expect("offered");
    assert_eq!(labels(&c), ["düzenliyor"]);
    assert_eq!(&snap.text(&path).expect("the text")[c.bytes.clone()], "dü");
    // a text with CRLF line endings
    let flow = edit(FLOW, "initial: düzenliyor", "initial: ‸").replace('\n', "\r\n");
    let (got, word) = offered("edit/flow.yaml", &flow);
    assert_eq!((got, word.as_str()), (vec!["düzenliyor".into(), "saving".into(), "saved".into()], ""));
    let flow = edit(FLOW, "  saving:\n    invoke:", "  saving:\n    ‸\n    invoke:").replace('\n', "\r\n");
    let got = offered("edit/flow.yaml", &flow).0;
    assert!(got.contains(&"title".to_string()) && !got.contains(&"invoke".to_string()), "{got:?}");
}

#[test]
fn a_tutorial_and_a_domain_name_the_flow_beside_them_and_the_flows_that_name_the_domain() {
    // a tutorial, which no schema covers, after a line of Turkish and Japanese: the flow's states and nodes
    let tutorial = edit(TUTORIAL, "  - end: saved", "  - end: s‸");
    assert_eq!(offered("edit/tutorial.yaml", &tutorial).0, ["saving", "saved"]);
    let tutorial = edit(TUTORIAL, "press: save", "press: ‸");
    assert_eq!(offered("edit/tutorial.yaml", &tutorial).0, ["page", "body", "save", "working"]);
    // a new action of the domain: the one a flow that names the domain invokes and no file of it gives
    let mut ws = made_up();
    ws.open(
        &file("edit/flow.yaml"),
        FLOW.replace("invoke: { action: saveNote }", "invoke: { action: archiveNote }"),
        1,
    );
    let domain = edit(DOMAIN, "  dropNote:", "  ar‸\n  dropNote:");
    let at = domain.find(CARET).expect("a caret");
    let path = file("api/domain.yaml");
    ws.open(&path, domain.replacen(CARET, "", 1), 1);
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    let c = complete(&index, &mut t0, &snap, &path, at).expect("offered");
    assert_eq!(labels(&c), ["archiveNote"]);
    assert_eq!(c.items[0].detail.as_deref(), Some("action · in flow.yaml"));
    // a policy's `do`: the domain's actions, given in it
    let domain = edit(DOMAIN, "do: [saveNote]", "do: [saveNote, ‸]");
    assert_eq!(offered("api/domain.yaml", &domain).0, ["saveNote", "dropNote"]);
    // a variable's values where one is given it, and the domain's actors for `by`
    let flow = edit(
        FLOW,
        "  opened: { values: [false, true], initial: false }",
        "  opened: { values: [false, true], initial: ‸ }",
    );
    // `any`, then the variable's values as it gives them
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["any", "false", "true"]);
    let flow = edit(FLOW, "  open: { set: { opened: true } }", "  open: { set: { opened: ‸ } }");
    assert_eq!(offered("edit/flow.yaml", &flow).0, ["false", "true"]);
    let domain = DOMAIN.replace("policies:", "actors:\n  owner: { title: Notun sahibi 日本 }\npolicies:");
    let mut ws = made_up();
    ws.open(&file("api/domain.yaml"), domain, 1);
    let flow = edit(FLOW, "    invoke: { action: saveNote }", "    by: ‸\n    invoke: { action: saveNote }");
    let at = flow.find(CARET).expect("a caret");
    let path = file("edit/flow.yaml");
    ws.open(&path, flow.replacen(CARET, "", 1), 1);
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    let c = complete(&index, &mut t0, &snap, &path, at).expect("offered");
    assert_eq!(labels(&c), ["owner", "human", "ai", "agent", "ci"]);
    assert_eq!(c.items[0].documentation.as_deref(), Some("Notun sahibi 日本"));
}
