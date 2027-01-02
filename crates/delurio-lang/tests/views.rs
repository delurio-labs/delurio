// What the graph and design views draw: `delurio/model`, the flow at the caret as its states and transitions with their
// places, and `delurio/screens`, its screens, each answer with the version of its shape. On a made-up flow in Turkish
// and Japanese read through an unsaved buffer, a binding of it in another folder, and on the CLI's examples.

use std::sync::Arc;

use delurio_core::graph;
use delurio_core::nodepath::normalize;
use delurio_core::sources::{Disk, Overlay};
use delurio_core::wireframe;
use delurio_lang::index::Index;
use delurio_lang::pos::Encoding;
use delurio_lang::t0::T0;
use delurio_lang::views::{MODEL_VERSION, model, screens};
use delurio_lang::workspace::{Snapshot, Workspace};

const ROOT: &str = "/delurio-lang-views-test/ağaç 日本";

const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: demo.edit
title: Düzenle 日本語
context:
  opened: { values: [false, true], initial: false }
effects:
  open: { set: { opened: true } }
initial: editing
states:
  editing:
    title: Düzenle ğ ş ı İ
    by: human
    on:
      SAVE: { say: \"日本語 ğ\", target: saving, guard: opened, effect: [open] }
      OPEN: [{ target: editing, guard: \"not opened\" }, editing]
  saving:
    invoke: { action: saveNote }
    on: { DONE: saved, FAIL: editing }
    always: [{ target: saved, guard: opened }]
  saved: { type: final, goal: true }
";

const UI: &str = "schema: delurio-graph/0
kind: ui
id: demo.edit
flow: demo.edit
catalog: catalog/tr.json
locales: [tr]
nodes:
  page: { type: page, component: Page, role: main, in: [editing, saving] }
  body: { type: field, component: TextField, role: textbox, name: { key: Edit.body }, in: [editing] }
  save: { type: action, component: Button, role: button, name: { key: Edit.save }, emits: SAVE, in: [editing] }
  working: { type: status, component: Status, role: status, text: { key: Edit.working }, in: [saving] }
";

const TR: &str =
    "{\n  \"Edit.body\": \"Metin ğ\",\n  \"Edit.save\": \"Kaydet 日本\",\n  \"Edit.working\": \"Kaydediliyor\"\n}\n";

const ELSEWHERE: &str = "schema: delurio-graph/0
kind: binding
flow: demo.edit
apps:
  notes: http://127.0.0.1:3000
states:
  saving: { url: \"{notes}/notlar/*\" }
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
        ("bindings/edit.binding.yaml", ELSEWHERE),
        ("api/domain.yaml", "schema: delurio-graph/0\nkind: domain\nid: demo.api\n"),
    ] {
        disk.put(&file(rel), text);
    }
    Workspace::new(ROOT, Arc::new(disk))
}

fn indexed(snap: &Snapshot) -> (Index, T0) {
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, snap);
    (index, t0)
}

fn at(snap: &Snapshot, rel: &str, needle: &str) -> usize {
    snap.text(&file(rel)).unwrap().find(needle).unwrap_or_else(|| panic!("{needle} in {rel}"))
}

/// a state as the test reads it: id, title, ends, goal, by, invokes
type StateRow<'a> = (&'a str, &'a str, bool, bool, Option<&'a str>, Option<&'a str>);

#[test]
fn the_model_is_the_flows_states_and_transitions_each_at_its_place() {
    let ws = made_up();
    let snap = ws.snapshot();
    let (index, mut t0) = indexed(&snap);
    let flow = file("edit/flow.yaml");
    // the caret inside `saving`'s block, on its invoke
    let m = model(&index, &mut t0, &snap, &flow, Some(at(&snap, "edit/flow.yaml", "saveNote"))).unwrap();
    assert_eq!(m.version, MODEL_VERSION);
    assert_eq!(
        (m.id.as_deref(), m.title.as_deref(), m.file.as_str()),
        (Some("demo.edit"), Some("Düzenle 日本語"), &*flow)
    );
    assert_eq!((m.initial.as_deref(), m.at.as_deref()), (Some("editing"), Some("saving")));
    let states: Vec<StateRow> =
        m.states.iter().map(|s| (&*s.id, &*s.title, s.ends, s.goal, s.by.as_deref(), s.invokes.as_deref())).collect();
    assert_eq!(
        states,
        [
            ("editing", "Düzenle ğ ş ı İ", false, false, Some("human"), None),
            ("saving", "Saving", false, false, None, Some("action saveNote")),
            ("saved", "Saved", true, true, None, None),
        ]
    );
    let shown: Vec<String> = m
        .transitions
        .iter()
        .map(|t| {
            let event = t.event.as_deref().unwrap_or("always");
            let place = t.place.as_ref().unwrap();
            let r = place.range_in(&snap, Encoding::Utf16).unwrap();
            let text = snap.text(&place.path).unwrap();
            format!(
                "{} {event}@{}:{} {} -> {} [{}] {:?}{}",
                t.from,
                r.start.line + 1,
                r.start.character + 1,
                &text[place.bytes.clone()],
                t.target.as_deref().unwrap_or("-"),
                t.guard.as_deref().unwrap_or(""),
                t.effects,
                t.say.as_deref().map(|s| format!(" «{s}»")).unwrap_or_default()
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            "editing SAVE@15:7 SAVE -> saving [opened] [\"open\"] «日本語 ğ»",
            "editing OPEN@16:7 OPEN -> editing [not opened] []",
            "editing OPEN@16:7 OPEN -> editing [] []",
            "saving DONE@19:11 DONE -> saved [] []",
            "saving FAIL@19:24 FAIL -> editing [] []",
            "saving always@17:3 saving -> saved [opened] []",
        ]
    );
    // each state's place is its key
    for s in &m.states {
        let p = s.place.as_ref().unwrap();
        assert_eq!(&snap.text(&p.path).unwrap()[p.bytes.clone()], s.id);
    }
    // the caret in the context, above the states: no state; on the last state's line: it
    let none = model(&index, &mut t0, &snap, &flow, Some(at(&snap, "edit/flow.yaml", "opened:"))).unwrap();
    assert_eq!(none.at, None);
    let last = model(&index, &mut t0, &snap, &flow, Some(at(&snap, "edit/flow.yaml", "goal: true"))).unwrap();
    assert_eq!(last.at.as_deref(), Some("saved"));
}

#[test]
fn the_flow_at_the_caret_is_the_files_folder_or_the_one_a_binding_binds() {
    let ws = made_up();
    let snap = ws.snapshot();
    let (index, mut t0) = indexed(&snap);
    // from the screens, on a state a node is shown in
    let ui = file("edit/ui.yaml");
    let m = model(&index, &mut t0, &snap, &ui, Some(at(&snap, "edit/ui.yaml", "saving]") + 2)).unwrap();
    assert_eq!((m.id.as_deref(), m.at.as_deref()), (Some("demo.edit"), Some("saving")));
    // from the catalog
    let tr = file("edit/catalog/tr.json");
    assert_eq!(model(&index, &mut t0, &snap, &tr, None).unwrap().file, file("edit/flow.yaml"));
    // from a binding in another folder, on the state it binds
    let binding = file("bindings/edit.binding.yaml");
    let m = model(&index, &mut t0, &snap, &binding, Some(at(&snap, "bindings/edit.binding.yaml", "saving"))).unwrap();
    assert_eq!((m.file.as_str(), m.at.as_deref()), (&*file("edit/flow.yaml"), Some("saving")));
    let s = screens(&index, &snap, &binding, None).unwrap();
    assert_eq!(s.id.as_deref(), Some("demo.edit"));
    // a domain is of no flow
    let e = model(&index, &mut t0, &snap, &file("api/domain.yaml"), None).unwrap_err();
    assert!(e.contains("is of no flow"), "{e}");
    assert!(screens(&index, &snap, &file("api/domain.yaml"), None).is_err());
}

#[test]
fn a_flow_that_starts_another_is_drawn_as_itself() {
    let start = "schema: delurio-graph/0
kind: flow
id: demo.start
initial: choosing
states:
  choosing: { by: human, on: { EDIT: { target: editing, starts: { flow: demo.edit } } } }
  editing: { type: final, goal: true }
";
    let needs = "schema: delurio-graph/0
kind: needs
flow: demo.start
needs: []
";
    let mut ws = made_up();
    for (rel, text) in [("start/flow.yaml", start), ("start/needs.yaml", needs)] {
        ws.open(&file(rel), text.to_owned(), 1);
    }
    let snap = ws.snapshot();
    let (index, mut t0) = indexed(&snap);
    for rel in ["start/flow.yaml", "start/needs.yaml"] {
        let m = model(&index, &mut t0, &snap, &file(rel), None).unwrap();
        assert_eq!((m.id.as_deref(), &*m.file), (Some("demo.start"), &*file("start/flow.yaml")), "{rel}");
    }
    let caret = at(&snap, "start/flow.yaml", "by: human");
    let m = model(&index, &mut t0, &snap, &file("start/flow.yaml"), Some(caret)).unwrap();
    assert_eq!(m.at.as_deref(), Some("choosing"));
}

#[test]
fn the_screens_are_each_state_that_shows_a_node_read_through_the_unsaved_buffer() {
    let mut ws = made_up();
    let snap = ws.snapshot();
    let (index, _) = indexed(&snap);
    let ui = file("edit/ui.yaml");
    let s = screens(&index, &snap, &ui, Some(at(&snap, "edit/ui.yaml", "editing]"))).unwrap();
    assert_eq!((s.version, s.at.as_deref()), (MODEL_VERSION, Some("editing")));
    let states: Vec<(&str, &str, bool)> = s.screens.iter().map(|x| (&*x.state, &*x.title, x.ends)).collect();
    assert_eq!(states, [("editing", "Düzenle ğ ş ı İ", false), ("saving", "Saving", false)]);
    let editing = &s.screens[0];
    let nodes: Vec<(&str, Option<&str>, Option<&str>)> =
        editing.expected.iter().map(|e| (&*e.id, e.role.as_deref(), e.name.as_deref())).collect();
    // the page is the screen itself: nothing is drawn for it
    assert_eq!(nodes, [("body", Some("textbox"), Some("Metin ğ")), ("save", Some("button"), Some("Kaydet 日本"))]);
    assert!(editing.wireframe.contains("data-node=\"save\""), "{}", editing.wireframe);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);

    // the buffer, unsaved: a node shown in `saved` too, whose words no catalog key gives
    let buffer = UI.replace("in: [saving] }", "in: [saving, saved] }").replace("Edit.working", "Edit.yok");
    ws.open(&ui, buffer, 1);
    let snap = ws.snapshot();
    let (index, _) = indexed(&snap);
    let s = screens(&index, &snap, &ui, None).unwrap();
    let states: Vec<&str> = s.screens.iter().map(|x| &*x.state).collect();
    assert_eq!(states, ["editing", "saving", "saved"]);
    assert!(s.screens[2].ends);
    assert!(s.warnings.iter().any(|w| w.contains("Edit.yok")), "{:?}", s.warnings);

    // a flow.yaml that is no YAML: its load's error
    ws.open(&file("edit/flow.yaml"), "states: [\n", 1);
    let snap = ws.snapshot();
    let (index, _) = indexed(&snap);
    assert!(screens(&index, &snap, &ui, None).is_err());
}

#[test]
fn on_the_examples_each_flows_screens_are_the_ones_its_page_and_kit_check_draw() {
    let root = normalize(&format!("{}/../../examples", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string();
    let ws = Workspace::on_disk(&root);
    let snap = ws.snapshot();
    let (index, mut t0) = indexed(&snap);
    let mut flows = 0;
    for f in delurio_lang::index::files(&snap) {
        if !f.ends_with("/ui.yaml") {
            continue;
        }
        flows += 1;
        let s = screens(&index, &snap, &f, None).unwrap_or_else(|e| panic!("{f}: {e}"));
        let dir = delurio_core::nodepath::dirname(&f);
        let g = graph::load(&dir).unwrap();
        let check = wireframe::render_check_screens(&g, None, &mut |_| {});
        let ours: Vec<_> = s.screens.iter().flat_map(|x| x.expected.iter().cloned()).collect();
        assert_eq!(ours, check.expected, "{f}");
        let m = model(&index, &mut t0, &snap, &f, None).unwrap();
        assert_eq!(m.states.len(), g.flow().states().count(), "{f}");
        assert!(m.states.iter().all(|s| s.place.is_some()), "{f}");
        assert!(m.transitions.iter().all(|t| t.place.is_some()), "{f}");
    }
    assert_eq!(flows, 4);
}
