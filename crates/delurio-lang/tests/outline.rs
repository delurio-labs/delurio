// A file's outline: every name it gives, each inside the one it is written in, with the bytes it holds read from the
// indentation. On made-up files in Turkish and Japanese (block and one-line styles, CRLF), and on every file of the
// CLI's examples and, by hand, of delurio's graphs (DELURIO_OUTLINE_ROOT): each name given once, inside its extent,
// each child inside its parent, siblings apart and in order.

use std::sync::Arc;

use delurio_core::nodepath::normalize;
use delurio_core::sources::{Disk, Overlay};
use delurio_lang::index::{self, Kind, Role};
use delurio_lang::outline::{Outline, outline};
use delurio_lang::t0::T0;
use delurio_lang::workspace::{Snapshot, Workspace};

const ROOT: &str = "/delurio-lang-outline-test/ağaç";

const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: notes.edit
title: Notu düzenle
context:
  dolu: { values: [false, true], initial: false }
guards:
  canSave: \"dolu and state == 'düzenliyor'\"
effects:
  fill: { set: { dolu: true } }
initial: düzenliyor
states:
  # the first step
  düzenliyor:
    title: Notu düzenliyor 日本語
    description: >-
      Kişi metni yazar,
      satır satır.

    on:
      TYPE: { target: düzenliyor, effect: [fill] }
      SAVE:
        - { target: saving, guard: canSave }
        # a comment at the left edge says nothing
# here neither
        - düzenliyor
  saving:
    title: Kaydediyor
    invoke: { action: saveNote }
    on: { DONE: saved, FAIL: düzenliyor }
  saved: { title: Kaydedildi, type: final }
assertions:
  - { id: closed, never: \"state == 'saved' and dolu == false\" }
";

const UI: &str = "schema: delurio-graph/0
kind: ui
id: notes.edit
flow: notes.edit
nodes:
  page: { type: page, role: main, in: [düzenliyor] }
  save:
    type: action
    role: button
    emits: SAVE
";

const DOMAIN: &str = "schema: delurio-graph/0
kind: domain
id: notes.api
entities:
  Note:
    title: Bir not
    fields: { id: { type: string } }
actions:
  saveNote: { route: \"PUT /notes/{id}\" }
  readNote: { serverFn: GET }
invariants:
  - { id: one-owner, rule: Her notun bir sahibi var }
  - id: no-empty
    rule: Boş not yok
";

const TR: &str = "{\n  \"Edit.save\": \"Kaydet\",\n  \"日本.保存\": \"保存\"\n}\n";

fn file(rel: &str) -> String {
    format!("{ROOT}/{rel}")
}

fn made_up(flow: &str) -> Workspace {
    let mut disk = Overlay::new(Arc::new(Disk));
    for (rel, text) in
        [("edit/flow.yaml", flow), ("edit/ui.yaml", UI), ("edit/catalog/tr.json", TR), ("api/domain.yaml", DOMAIN)]
    {
        disk.put(&file(rel), text);
    }
    Workspace::new(ROOT, Arc::new(disk))
}

/// an outline as lines: `kind name (detail) "first line of what it holds"`, children indented
fn shown(text: &str, items: &[Outline], depth: usize, out: &mut Vec<String>) {
    for o in items {
        let held = &text[o.bytes.clone()];
        let first = held.lines().next().unwrap_or_default();
        let last = held.lines().last().unwrap_or_default();
        let detail = o.detail.as_deref().map(|d| format!(" ({d})")).unwrap_or_default();
        let to = if held.lines().count() > 1 { format!(" .. {:?}", last.trim()) } else { String::new() };
        out.push(format!("{}{} {}{detail} {:?}{to}", "  ".repeat(depth), o.kind.as_str(), o.name, first));
        assert_eq!(&text[o.name_bytes.clone()], o.name, "{o:?}");
        shown(text, &o.children, depth + 1, out);
    }
}

fn lines(snap: &Snapshot, t0: &mut T0, rel: &str) -> Vec<String> {
    let path = file(rel);
    let text = snap.text(&path).expect("the file");
    let mut out = Vec::new();
    shown(&text, &outline(t0, snap, &path), 0, &mut out);
    out
}

#[test]
fn a_flow_shows_its_states_with_their_events_and_a_screen_its_nodes() {
    let snap = made_up(FLOW).snapshot();
    let mut t0 = T0::new();
    assert_eq!(
        lines(&snap, &mut t0, "edit/flow.yaml"),
        [
            "variable dolu (false, true) \"dolu: { values: [false, true], initial: false }\"",
            "guard canSave (dolu and state == 'düzenliyor') \"canSave: \\\"dolu and state == 'düzenliyor'\\\"\"",
            "effect fill \"fill: { set: { dolu: true } }\"",
            "state düzenliyor (Notu düzenliyor 日本語) \"düzenliyor:\" .. \"- düzenliyor\"",
            "  event TYPE (→ düzenliyor) \"TYPE: { target: düzenliyor, effect: [fill] }\"",
            "  event SAVE (→ saving | düzenliyor) \"SAVE:\" .. \"- düzenliyor\"",
            "state saving (Kaydediyor) \"saving:\" .. \"on: { DONE: saved, FAIL: düzenliyor }\"",
            "  event DONE (→ saved) \"DONE\"",
            "  event FAIL (→ düzenliyor) \"FAIL\"",
            "state saved (Kaydedildi) \"saved: { title: Kaydedildi, type: final }\"",
        ]
    );
    assert_eq!(
        lines(&snap, &mut t0, "edit/ui.yaml"),
        [
            "node page (page · main) \"page: { type: page, role: main, in: [düzenliyor] }\"",
            "node save (action · button) \"save:\" .. \"emits: SAVE\"",
        ]
    );
    assert_eq!(
        lines(&snap, &mut t0, "api/domain.yaml"),
        [
            "entity Note (Bir not) \"Note:\" .. \"fields: { id: { type: string } }\"",
            "action saveNote (PUT /notes/{id}) \"saveNote: { route: \\\"PUT /notes/{id}\\\" }\"",
            "action readNote (server function GET) \"readNote: { serverFn: GET }\"",
            "invariant one-owner (Her notun bir sahibi var) \"one-owner\"",
            "invariant no-empty (Boş not yok) \"no-empty\"",
        ]
    );
    assert_eq!(
        lines(&snap, &mut t0, "edit/catalog/tr.json"),
        [
            "catalog key Edit.save (Kaydet) \"\\\"Edit.save\\\": \\\"Kaydet\\\",\"",
            "catalog key 日本.保存 (保存) \"\\\"日本.保存\\\": \\\"保存\\\"\""
        ]
    );
}

#[test]
fn a_crlf_text_and_a_part_that_is_no_yaml_keep_their_outline() {
    let crlf = FLOW.replace('\n', "\r\n");
    let snap = made_up(&crlf).snapshot();
    let mut t0 = T0::new();
    let path = file("edit/flow.yaml");
    let items = outline(&mut t0, &snap, &path);
    let state = items.iter().find(|o| o.name == "saving").expect("the state");
    assert!(crlf[state.bytes.clone()].ends_with("FAIL: düzenliyor }"), "{:?}", &crlf[state.bytes.clone()]);
    assert_eq!(state.children.len(), 2);
    // a key typed before its colon in one state: the others stay
    let mut ws = made_up(FLOW);
    ws.open(&path, FLOW.replacen("  saving:\n", "  saving:\n    yazıyor 日本\n", 1).as_str(), 1);
    let snap = ws.snapshot();
    let names: Vec<String> = outline(&mut t0, &snap, &path).into_iter().map(|o| o.name).collect();
    assert!(names.contains(&"düzenliyor".to_string()) && names.contains(&"saved".to_string()), "{names:?}");
    // a file that gives no name
    assert!(outline(&mut t0, &snap, &file("nowhere/flow.yaml")).is_empty());
}

/// every name the file gives once, inside its extent; each child inside its parent; siblings in order, apart
fn holds_together(snap: &Snapshot, t0: &mut T0, path: &str) -> usize {
    let text = snap.text(path).expect("the file");
    let items = outline(t0, snap, path);
    fn walk(text: &str, items: &[Outline], within: std::ops::Range<usize>, names: &mut Vec<(Kind, String, usize)>) {
        let mut after = within.start;
        for o in items {
            assert!(o.bytes.start <= o.name_bytes.start && o.name_bytes.end <= o.bytes.end, "{o:?}");
            assert!(within.start <= o.bytes.start && o.bytes.end <= within.end, "{o:?} outside {within:?}");
            assert!(after <= o.bytes.start, "{o:?} overlaps the one before it");
            assert_eq!(&text[o.name_bytes.clone()], o.name);
            names.push((o.kind, o.name.clone(), o.name_bytes.start));
            after = o.bytes.end;
            walk(text, &o.children, o.bytes.clone(), names);
        }
    }
    let mut names = Vec::new();
    walk(&text, &items, 0..text.len(), &mut names);
    let mut given: Vec<(Kind, String, usize)> = t0
        .symbols(snap, path)
        .into_iter()
        .filter(|s| s.role == Role::Definition && !matches!(s.kind, Kind::Flow | Kind::Domain))
        .map(|s| (s.kind, s.name.to_string(), s.bytes.start))
        .collect();
    names.sort();
    given.sort();
    assert_eq!(names, given, "{path}");
    names.len()
}

#[test]
fn every_example_file_holds_together() {
    let root = normalize(&format!("{}/../../examples", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string();
    let snap = Workspace::on_disk(&root).snapshot();
    let mut t0 = T0::new();
    let files = index::files(&snap);
    let n: usize = files.iter().map(|f| holds_together(&snap, &mut t0, f)).sum();
    assert!(n > 100, "{n} names in {} files", files.len());
}

/// by hand: `DELURIO_OUTLINE_ROOT=~/delurio/graphs cargo test --release -p delurio-lang --test outline -- --ignored
/// --nocapture`
#[test]
#[ignore]
fn delurio_graphs_hold_together() {
    let Ok(root) = std::env::var("DELURIO_OUTLINE_ROOT") else { return };
    let snap = Workspace::on_disk(&root).snapshot();
    let mut t0 = T0::new();
    let files = index::files(&snap);
    let started = std::time::Instant::now();
    let n: usize = files.iter().map(|f| holds_together(&snap, &mut t0, f)).sum();
    eprintln!("{} files, {n} names in their outlines, in {:?}", files.len(), started.elapsed());
}
