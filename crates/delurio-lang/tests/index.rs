// The symbol index: every id a graph gives or names, at its own bytes, with its kind, its role and its scope; each
// name tied to where it is given, across a flow's files, its domain and its nav. On a made-up flow in Turkish and
// Japanese, on the CLI's examples, and by hand on delurio's own graphs (DELURIO_INDEX_ROOT).

use std::collections::BTreeMap;
use std::sync::Arc;

use delurio_core::nodepath::normalize;
use delurio_core::sources::{Disk, Overlay};
use delurio_lang::index::{Index, Kind, Role, Scope, Symbol};
use delurio_lang::t0::T0;
use delurio_lang::workspace::{Snapshot, Workspace};

fn examples() -> String {
    normalize(&format!("{}/../../examples", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string()
}

/// every file under a folder the index may read: YAML, and JSON in a catalog folder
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
            } else if name.ends_with(".yaml") || (name.ends_with(".json") && dir.ends_with("catalog")) {
                files.push(p.to_string_lossy().into_owned());
            }
        }
    }
    files.sort();
    files
}

/// the index of every file, as T0 reads them
fn index_of(t0: &mut T0, snap: &Snapshot, files: &[String]) -> Index {
    let mut index = Index::new();
    for f in files {
        index.set(f, t0.symbols(snap, f));
    }
    index
}

/// the names no definition gives, by kind: "name (file)". And none is given twice in one file but an event (by each
/// state that handles it); a name of an expression is a guard's or a variable's, not both; a domain is given in one
/// folder, domain.yaml first
fn unresolved(index: &Index) -> BTreeMap<Kind, Vec<String>> {
    let mut out: BTreeMap<Kind, Vec<String>> = BTreeMap::new();
    for (path, s) in index.all() {
        let given = index.resolve(s);
        // a nav's words that no catalog gives are plain words, not a name
        if !matches!(s.role, Role::Definition | Role::Words) && given.is_empty() {
            out.entry(s.kind).or_default().push(format!("{} ({path})", s.name));
        }
        let mut files: Vec<&str> = given.iter().map(|(p, _)| *p).collect();
        files.dedup();
        if s.kind != Kind::Event {
            assert!(files.len() == given.len(), "{path}: {s:?} is given twice in one file: {given:#?}");
        }
        if s.kind == Kind::Name {
            assert!(given.len() <= 1, "{path}: {s:?} is both a guard and a variable: {given:#?}");
        }
        if s.kind == Kind::Domain {
            let mut folders: Vec<String> = given.iter().map(|(p, _)| delurio_core::nodepath::dirname(p)).collect();
            folders.dedup();
            assert!(folders.len() <= 1, "{path}: the domain {} is given in {folders:?}", s.name);
            assert!(given.first().is_none_or(|(p, _)| p.ends_with("/domain.yaml")), "{given:#?}");
        }
    }
    out.values_mut().for_each(|v| v.sort());
    out
}

/// what a symbol covers in its file
fn covers(snap: &Snapshot, path: &str, s: &Symbol) -> String {
    snap.text(path).expect("the file")[s.bytes.clone()].to_string()
}

#[test]
fn every_name_the_examples_give_is_where_their_graphs_give_it() {
    let root = examples();
    let files = files_under(&root);
    let snap = Workspace::on_disk(&root).snapshot();
    let mut t0 = T0::new();
    let index = index_of(&mut t0, &snap, &files);
    // the one name no example gives: the sign-in flow qauth.authorize waits for, which is not written here
    let left = unresolved(&index);
    let flow = format!("qauth.login ({root}/qauth-authorize/flow.yaml)");
    assert_eq!(left, BTreeMap::from([(Kind::Flow, vec![flow])]));
    // every symbol covers its name
    for (path, s) in index.all() {
        let text = covers(&snap, path, s);
        assert!(text == *s.name || text.contains(&*s.name), "{path}: {s:?} covers {text:?}");
    }
    // every kind the examples have is there
    let mut kinds: Vec<Kind> = index.all().map(|(_, s)| s.kind).collect();
    kinds.sort();
    kinds.dedup();
    for k in [
        Kind::Flow,
        Kind::Domain,
        Kind::State,
        Kind::Event,
        Kind::Guard,
        Kind::Effect,
        Kind::Variable,
        Kind::Name,
        Kind::Node,
        Kind::CatalogKey,
        Kind::Action,
        Kind::Entity,
    ] {
        assert!(kinds.contains(&k), "{k:?} in {kinds:?}");
    }
}

const ROOT: &str = "/delurio-lang-index-test/ağaç 日本";

const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: demo.edit
domain: demo.api
title: Düzenle 日本語
context:
  opened: { values: [false, true], initial: false }
guards:
  canSave: \"opened and state in ['editing', 'saving']\"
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
      OPEN: [{ target: editing, guard: \"not opened\", effect: [open] }, editing]
  saving:
    invoke: { action: saveNote }
    on: { DONE: saved, FAIL.conflict: editing, FAIL: editing }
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
task: { key: Edit.task }
focus: { saving: working, editing: [body, { node: save }] }
nodes:
  page: { type: page, role: main, in: [editing, saving], initialFocus: body }
  body: { type: field, role: textbox, text: { key: Edit.body }, holds: Note.body, in: [editing] }
  save:
    type: action
    role: button
    name: { oneOf: [Edit.save, 日本.保存] }
    emits: SAVE
    when: \"opened or not opened\"
    in: [editing]
    whenGone: [body, page]
  working: { type: status, role: status, text: { labelledBy: page }, in: [saving] }
edges:
  - { triggers: [save, saving] }
  - { returnsFocus: [page, opener] }
";

const TR: &str = "{\n  \"Edit.task\": \"Notu düzenle\",\n  \"Edit.body\": \"Metin ğ\",\n  \"Edit.save\": \"Kaydet\",\n  \"日本.保存\": \"保存\"\n}\n";
const JA: &str = "{\n  \"Edit.task\": \"編集\",\n  \"Edit.body\": \"本文\",\n  \"Edit.save\": \"保存\",\n  \"日本.保存\": \"保存\"\n}\n";

const DOMAIN: &str = "schema: delurio-graph/0
kind: domain
id: demo.api
entities:
  Note: { fields: { id: { type: string }, body: { type: string }, owner: { type: string, references: Owner } } }
  Owner: { fields: { id: { type: string } } }
actions:
  saveNote: { route: \"PUT /notlar/{id}\", title: Kaydeder 日本, result: { returns: Note } }
policies:
  - { actor: owner, do: [saveNote], read: [Note], write: [Note] }
invariants:
  - { id: one-owner, rule: Her notun bir sahibi var }
";

const NAV: &str = "schema: delurio-graph/0
kind: nav
id: demo.nav
frames:
  site: { title: Site 日本 }
pages:
  home: { route: /, title: Ana sayfa, frame: site }
  notes: { route: /notlar, title: Notlar, frame: site }
entries:
  - { from: frame:site, to: home, how: menu, label: Ana sayfa }
  - { from: [home, frame:site], to: notes, how: link, label: Notlar }
goals:
  - { id: find, say: Bul, page: notes, for: [owner] }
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
  - show: editing
    focus: [body]
    press: save
    after: [SAVE]
  - end: saved
";

fn file(rel: &str) -> String {
    format!("{ROOT}/{rel}")
}

/// a workspace over the made-up graphs, in memory: a flow with its screens and catalogs, needs and a tutorial, its
/// domain in a folder beside it, a nav, and a second flow with the same state names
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

fn made_up_files() -> Vec<String> {
    [
        "edit/flow.yaml",
        "edit/ui.yaml",
        "edit/catalog/tr.json",
        "edit/catalog/ja.json",
        "edit/needs.yaml",
        "edit/tutorial.yaml",
        "api/domain.yaml",
        "nav/nav.yaml",
        "other/flow.yaml",
    ]
    .iter()
    .map(|r| file(r))
    .collect()
}

/// the symbols of a file of a kind, role and name, each with what it covers
fn of<'a>(index: &'a Index, path: &str, kind: Kind, role: Role, name: &str) -> Vec<&'a Symbol> {
    index.file(path).iter().filter(|s| s.kind == kind && s.role == role && *s.name == *name).collect()
}

#[test]
fn each_kind_of_id_is_found_where_it_is_given_and_named() {
    let ws = made_up();
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    let index = index_of(&mut t0, &snap, &made_up_files());
    let (flow, ui, tr, ja) =
        (file("edit/flow.yaml"), file("edit/ui.yaml"), file("edit/catalog/tr.json"), file("edit/catalog/ja.json"));
    let (domain, nav, needs, tutorial) =
        (file("api/domain.yaml"), file("nav/nav.yaml"), file("edit/needs.yaml"), file("edit/tutorial.yaml"));
    let count = |path: &str, kind, role, name| of(&index, path, kind, role, name).len();
    use Kind::*;
    use Role::*;
    // the flow: its id, its states, events, guards, effects and context, given and named
    assert_eq!(count(&flow, Flow, Definition, "demo.edit"), 1);
    assert_eq!(count(&flow, Domain, Reference, "demo.api"), 1);
    assert_eq!(count(&flow, State, Definition, "editing"), 1);
    // initial, OPEN's two, FAIL.conflict and FAIL; and the guard's `state in [..]`
    assert_eq!(count(&flow, State, Reference, "editing"), 5);
    assert_eq!(count(&flow, State, Expression, "editing"), 1);
    // failures' key, SAVE's target, the guard's list
    assert_eq!(count(&flow, State, Reference, "saving"), 2);
    assert_eq!(count(&flow, State, Expression, "saving"), 1);
    assert_eq!(count(&flow, State, Expression, "saved"), 1, "state == 'saved'");
    assert_eq!(count(&flow, Event, Definition, "SAVE"), 1);
    assert_eq!(count(&flow, Event, Reference, "SAVE"), 1, "main");
    assert_eq!(count(&flow, Event, Definition, "FAIL.conflict"), 1);
    assert_eq!(count(&flow, Guard, Definition, "canSave"), 1);
    assert_eq!(count(&flow, Name, Reference, "canSave"), 1);
    assert_eq!(count(&flow, Variable, Definition, "opened"), 1);
    assert_eq!(count(&flow, Variable, Reference, "opened"), 1, "set");
    // the guard, OPEN's guard, the assertion
    assert_eq!(count(&flow, Name, Expression, "opened"), 3);
    assert_eq!(count(&flow, Effect, Definition, "open"), 1);
    assert_eq!(count(&flow, Effect, Reference, "open"), 2);
    assert_eq!(count(&flow, Action, Reference, "saveNote"), 2);
    // the ui: nodes, the states they are shown in, their words, events and focus
    assert_eq!(count(&ui, Flow, Reference, "demo.edit"), 1);
    assert_eq!(count(&ui, Node, Definition, "save"), 1);
    // focus, triggers
    assert_eq!(count(&ui, Node, Reference, "save"), 2);
    // initialFocus, focus, whenGone
    assert_eq!(count(&ui, Node, Reference, "body"), 3);
    // labelledBy, whenGone, returnsFocus; not `opener`
    assert_eq!(count(&ui, Node, Reference, "page"), 3);
    assert_eq!(count(&ui, Node, Reference, "opener"), 0);
    assert_eq!(count(&ui, State, Reference, "saving"), 4, "focus's key, two `in`s, triggers");
    assert_eq!(count(&ui, Event, Reference, "SAVE"), 1);
    assert_eq!(count(&ui, Name, Expression, "opened"), 2);
    assert_eq!(count(&ui, CatalogKey, Reference, "Edit.task"), 1);
    assert_eq!(count(&ui, CatalogKey, Reference, "日本.保存"), 1);
    assert_eq!(count(&ui, Entity, Reference, "Note"), 1, "holds: Note.body");
    // the catalogs: each key once per locale
    for c in [&tr, &ja] {
        assert_eq!(count(c, CatalogKey, Definition, "日本.保存"), 1);
        assert_eq!(count(c, CatalogKey, Definition, "Edit.body"), 1);
    }
    // the domain
    assert_eq!(count(&domain, Domain, Definition, "demo.api"), 1);
    assert_eq!(count(&domain, Entity, Definition, "Note"), 1);
    // returns, read, write
    assert_eq!(count(&domain, Entity, Reference, "Note"), 3);
    assert_eq!(count(&domain, Entity, Reference, "Owner"), 1, "references");
    assert_eq!(count(&domain, Action, Definition, "saveNote"), 1);
    assert_eq!(count(&domain, Action, Reference, "saveNote"), 1, "do");
    assert_eq!(count(&domain, Invariant, Definition, "one-owner"), 1);
    // the nav
    assert_eq!(count(&nav, Frame, Definition, "site"), 1);
    assert_eq!(count(&nav, Frame, Reference, "site"), 4, "two pages' frame, two entries' from");
    assert_eq!(count(&nav, Page, Definition, "notes"), 1);
    assert_eq!(count(&nav, Page, Reference, "notes"), 2, "to, goal");
    assert_eq!(count(&nav, Page, Reference, "home"), 2, "to, from");
    assert_eq!(
        count(&nav, CatalogKey, Words, "Notlar"),
        2,
        "a page's title, an entry's label: plain words here, no key"
    );
    // needs and the tutorial
    assert_eq!(count(&needs, State, Reference, "saved"), 1);
    assert_eq!(count(&needs, Node, Reference, "save"), 1);
    assert_eq!(count(&tutorial, Flow, Reference, "demo.edit"), 1);
    assert_eq!(count(&tutorial, State, Reference, "editing"), 1);
    assert_eq!(count(&tutorial, State, Reference, "saved"), 1);
    assert_eq!(count(&tutorial, Node, Reference, "save"), 1);
    assert_eq!(count(&tutorial, Event, Reference, "SAVE"), 1);
    // each covers its own name, in text with ğ and 日本 before it on its line
    for (path, s) in index.all() {
        assert_eq!(covers(&snap, path, s), *s.name, "{path}: {s:?}");
    }
    // and every name resolves but the actions of the other flow, which names no domain
    let other = file("other/flow.yaml");
    let left = BTreeMap::from([(Action, vec![format!("saveNote ({other})"), format!("saveNote ({other})")])]);
    assert_eq!(unresolved(&index), left);
}

#[test]
fn a_name_resolves_in_its_own_scope() {
    let ws = made_up();
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    let index = index_of(&mut t0, &snap, &made_up_files());
    let (flow, other, ui) = (file("edit/flow.yaml"), file("other/flow.yaml"), file("edit/ui.yaml"));
    // the ui's `saving` is the edit flow's, not the other flow's of the same name
    let named = of(&index, &ui, Kind::State, Role::Reference, "saving")[0];
    let given = index.resolve(named);
    assert_eq!(given.len(), 1);
    assert_eq!(given[0].0, flow);
    let in_other = &of(&index, &other, Kind::State, Role::Reference, "saving")[0];
    assert_eq!(index.resolve(in_other)[0].0, other);
    // a name an expression reads is a guard or a variable
    let opened = of(&index, &ui, Kind::Name, Role::Expression, "opened")[0];
    assert_eq!(index.resolve(opened).iter().map(|(_, s)| s.kind).collect::<Vec<_>>(), vec![Kind::Variable]);
    let guard = of(&index, &flow, Kind::Name, Role::Reference, "canSave")[0];
    assert_eq!(index.resolve(guard).iter().map(|(_, s)| s.kind).collect::<Vec<_>>(), vec![Kind::Guard]);
    // a catalog key is given once per locale
    let key = of(&index, &ui, Kind::CatalogKey, Role::Reference, "Edit.task")[0];
    let mut files: Vec<&str> = index.resolve(key).iter().map(|(p, _)| *p).collect();
    files.sort();
    assert_eq!(files, vec![file("edit/catalog/ja.json"), file("edit/catalog/tr.json")]);
    // the flow's domain is the one it names, in the folder beside it; the other flow names none
    let action = of(&index, &flow, Kind::Action, Role::Reference, "saveNote")[0];
    assert_eq!(index.domain_folder(&action.scope), Some(file("api")));
    assert_eq!(index.resolve(action)[0].0, file("api/domain.yaml"));
    let entity = of(&index, &ui, Kind::Entity, Role::Reference, "Note")[0];
    assert_eq!(index.resolve(entity)[0].0, file("api/domain.yaml"));
    let unnamed = &of(&index, &other, Kind::Action, Role::Reference, "saveNote")[0];
    assert!(matches!(&unnamed.scope, Scope::DomainOf(_)));
    assert!(index.resolve(unnamed).is_empty(), "the other flow names no domain");
    // the symbol at a place: inside a name, and with the caret right after it
    let at = FLOW.find("guard: canSave").expect("the guard") + "guard: ".len();
    assert_eq!(index.at(&flow, at + 2).map(|s| &*s.name), Some("canSave"));
    assert_eq!(index.at(&flow, at + "canSave".len()).map(|s| &*s.name), Some("canSave"));
    assert_eq!(index.at(&flow, 0), None);
}

#[test]
fn a_key_typed_changes_the_index_where_it_changed() {
    let mut ws = made_up();
    let flow = file("edit/flow.yaml");
    let mut t0 = T0::new();
    let before = t0.symbols(&ws.snapshot(), &flow);
    // a state renamed by hand where it is given: its references now name a state no one gives
    let renamed = FLOW.replacen("  saved: { type: final }", "  done: { type: final }", 1);
    ws.open(&flow, renamed.as_str(), 1);
    let snap = ws.snapshot();
    let after = t0.symbols(&snap, &flow);
    assert_eq!(after.len(), before.len());
    assert!(after.iter().any(|s| s.kind == Kind::State && s.role == Role::Definition && *s.name == *"done"));
    let mut index = index_of(&mut t0, &snap, &made_up_files());
    let left = unresolved(&index);
    assert_eq!(left.get(&Kind::State).map(Vec::len), Some(4), "{left:#?}");
    // a part that is no YAML for now, a key typed before its colon: the other parts' symbols stay
    let broken = renamed.replacen("  saving:\n", "  saving:\n    yazıyor 日本\n", 1);
    ws.open(&flow, broken.as_str(), 2);
    let snap = ws.snapshot();
    assert!(matches!(t0.file(&snap, &flow).read, delurio_lang::t0::Read::Parts { .. }));
    let partial = t0.symbols(&snap, &flow);
    assert!(partial.iter().any(|s| *s.name == *"editing" && s.role == Role::Definition));
    // the part that is no YAML gives nothing: its `invoke` is gone, `failures` still names the action
    assert_eq!(partial.iter().filter(|s| *s.name == *"saveNote").count(), 1);
    for s in &partial {
        assert_eq!(&broken[s.bytes.clone()], &*s.name);
    }
    index.set(&flow, partial);
    assert!(index.file(&flow).len() < after.len());
}

/// by hand, on delurio's own graphs: `DELURIO_INDEX_ROOT=~/delurio/graphs cargo test --release -p delurio-lang
/// --test index -- --ignored --nocapture`: how many symbols of each kind, how long the index took, and every name it
/// does not resolve
#[test]
#[ignore]
fn delurio_graphs_names_resolve() {
    let Ok(root) = std::env::var("DELURIO_INDEX_ROOT") else { return };
    let root = normalize(&root).trim_end_matches('/').to_string();
    let files = files_under(&root);
    let snap = Workspace::on_disk(&root).snapshot();
    let mut t0 = T0::new();
    let started = std::time::Instant::now();
    let index = index_of(&mut t0, &snap, &files);
    let took = started.elapsed();
    let mut kinds: BTreeMap<(Kind, Role), usize> = BTreeMap::new();
    for (_, s) in index.all() {
        *kinds.entry((s.kind, s.role)).or_default() += 1;
    }
    eprintln!("{} files, {} symbols, read in {took:?}", files.len(), index.all().count());
    for ((k, r), n) in &kinds {
        eprintln!("  {k:?} {r:?}: {n}");
    }
    for (path, s) in index.all() {
        let text = covers(&snap, path, s);
        assert!(text == *s.name || text.contains(&*s.name), "{path}: {s:?} covers {text:?}");
    }
    let started = std::time::Instant::now();
    let left = unresolved(&index);
    eprintln!("resolved every name in {:?}", started.elapsed());
    for (k, names) in &left {
        eprintln!("{k:?}: {} unresolved", names.len());
        for n in names {
            eprintln!("  {n}");
        }
    }
}
