// Hover: what a name is, read where it is given, in the snapshot's text. On a made-up workspace in Turkish and
// Japanese: a flow with its screens and two catalogs, its domain split across two files (an action's refusals in one,
// the policy that lets it in the other), and a nav.

use std::sync::Arc;

use delurio_core::sources::{Disk, Overlay};
use delurio_lang::hover::hover;
use delurio_lang::index::Index;
use delurio_lang::t0::T0;
use delurio_lang::workspace::{Snapshot, Workspace};

const ROOT: &str = "/delurio-lang-hover-test/ağaç";

const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: notes.edit
domain: notes.api
title: Notu düzenle
summary: Kişi notunu düzenler ve kaydeder.
status: proposed
context:
  dolu:
    values: [false, true]
    initial: false
    say: { \"false\": not boş, \"true\": not yazılmış }
guards:
  canSave: \"dolu and state == 'düzenliyor'\"
effects:
  fill: { set: { dolu: true } }
failures:
  saving: { from: saveNote, conflict: [CONFLICT] }
initial: düzenliyor
states:
  düzenliyor:
    title: Notu düzenliyor
    description: Kişi metni yazar 日本語.
    by: human
    on:
      TYPE: { target: düzenliyor, effect: [fill], say: Bir harf yazar }
      SAVE:
        - { target: saving, guard: canSave, say: Kaydet'e basar }
        - { target: düzenliyor, say: Boş not kaydedilmez }
  saving:
    title: Kaydediyor
    invoke: { action: saveNote }
    on: { DONE: saved, SAVE: saving, FAIL.conflict: düzenliyor, FAIL: düzenliyor }
  saved: { title: Kaydedildi, type: final }
";

const UI: &str = "schema: delurio-graph/0
kind: ui
id: notes.edit
flow: notes.edit
catalog: catalog/tr.json
locales: [tr, ja]
nodes:
  save: { type: action, role: button, name: { key: Edit.save }, emits: SAVE, in: [düzenliyor], when: \"dolu\" }
";

const TR: &str = "{\n  \"Edit.save\": \"Kaydet\"\n}\n";
const JA: &str = "{\n  \"Edit.save\": \"保存する\"\n}\n";

const DOMAIN: &str = "schema: delurio-graph/0
kind: domain
id: notes.api
title: Notlar
entities:
  Note:
    title: Bir not
    key: [id]
    fields:
      id: { type: string }
      body: { type: string, sensitivity: personal }
      owner: { type: string, references: Owner }
  Owner: { fields: { id: { type: string } } }
actions:
  saveNote: # kişi Kaydet'e basınca, 'tırnak' içinde # değil
    title: Notu kaydeder
    route: PUT /notes/{id}
    needs: session
    result: { returns: Note }
    refusals: # kodlar
      CONFLICT: { status: 409, note: Not başka yerde değişti } # the note wins over this
      NOT_YOURS: # başkasının notu 日本
        status: 403 # not a refusal's own line
        redirect: never
invariants:
  - { id: one-owner, rule: Her notun bir sahibi var, spec: RFC 0 §1 }
";

const POLICIES: &str = "schema: delurio-graph/0
kind: domain
id: notes.api
actions:
  saveNote:
    sideEffects: [audit:note.saved]
    refusals:
      TOO_LONG: { status: 422 }
policies:
  - { actor: owner, needs: session, where: notu yazan kişi, write: [Note], do: [saveNote] }
  - { actor: admin, do: [saveNote] }
";

const NAV: &str = "schema: delurio-graph/0
kind: nav
id: notes.nav
frames:
  site: { title: Site 日本 }
pages:
  home: { route: /, title: Ana sayfa, frame: site }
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
        ("api/domain.yaml", DOMAIN),
        ("api/policies.yaml", POLICIES),
        ("nav/nav.yaml", NAV),
    ] {
        disk.put(&file(rel), text);
    }
    Workspace::new(ROOT, Arc::new(disk))
}

/// what hover says at the `n`th `what` of a file, `plus` bytes into it
fn said(index: &Index, t0: &mut T0, snap: &Snapshot, rel: &str, what: &str, n: usize, plus: usize) -> String {
    let path = file(rel);
    let text = snap.text(&path).expect("the file");
    let at = text.match_indices(what).nth(n).unwrap_or_else(|| panic!("{what} #{n}")).0 + plus;
    let h = hover(index, t0, snap, &path, at).unwrap_or_else(|| panic!("a hover at {what}"));
    assert!(h.bytes.contains(&at) || h.bytes.end == at, "{h:?} at {at}");
    h.markdown
}

#[test]
fn a_name_says_what_it_is_where_it_is_given() {
    let snap = made_up().snapshot();
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &snap);
    let mut at = |rel: &str, what: &str, n: usize, plus: usize| said(&index, &mut t0, &snap, rel, what, n, plus);

    // a state, from a screen: its title, description, who takes it, what leaves it, and where it is given
    let s = at("edit/ui.yaml", "in: [düzenliyor]", 0, 6);
    assert!(s.starts_with("**state** `düzenliyor` · flow `notes.edit`\n"), "{s}");
    for part in [
        "Notu düzenliyor",
        "Kişi metni yazar 日本語.",
        "by `human`",
        "Handles `TYPE`, `SAVE`.",
        "Given in `edit/flow.yaml`.",
    ] {
        assert!(s.contains(part), "{part} in {s}");
    }
    // a state that runs an action, and an exit
    let s = at("edit/flow.yaml", "DONE: saved", 0, 6);
    assert!(s.contains("Kaydedildi") && s.contains("an exit (`type: final`)"), "{s}");
    assert!(!s.contains("Given in"), "given in the same file: {s}");
    let s = at("edit/flow.yaml", "  saving:\n", 0, 2);
    assert!(s.contains("runs action `saveNote`"), "{s}");

    // an event: each state's transitions with their `say`, a list in order
    let s = at("edit/ui.yaml", "emits: SAVE", 0, 7);
    assert!(s.starts_with("**event** `SAVE` · flow `notes.edit`\n"), "{s}");
    assert!(s.contains("- in `düzenliyor`, the first that holds:\n  - → `saving` if `canSave`: Kaydet'e basar\n  - → `düzenliyor`: Boş not kaydedilmez\n"), "{s}");
    assert!(s.contains("- in `saving` → `saving`\n"), "{s}");

    // a guard named by a transition, a context variable an expression reads
    let s = at("edit/flow.yaml", "guard: canSave", 0, 8);
    assert!(s.starts_with("**guard** `canSave`"), "{s}");
    assert!(s.contains("```\ndolu and state == 'düzenliyor'\n```"), "{s}");
    let s = at("edit/ui.yaml", "when: \"dolu\"", 0, 7);
    assert!(s.starts_with("**context variable** `dolu` · flow `notes.edit` · read by an expression here\n"), "{s}");
    assert!(s.contains("Starts as `false`.") && s.contains("- `false`: not boş\n- `true`: not yazılmış"), "{s}");
    // an effect
    let s = at("edit/flow.yaml", "effect: [fill]", 0, 9);
    assert!(s.contains("Sets `dolu` to `true`."), "{s}");

    // a node, from its definition: type, role, what it emits, where it is shown, its words in each locale
    let s = at("edit/ui.yaml", "  save:", 0, 2);
    assert!(s.starts_with("**node** `save` · flow `notes.edit`\n"), "{s}");
    for part in [
        "`action` · role `button` · emits `SAVE`",
        "Shown in `düzenliyor`.",
        "name: `Edit.save`",
        "- ja: 保存する",
        "- tr: Kaydet",
    ] {
        assert!(s.contains(part), "{part} in {s}");
    }
    // a catalog key, from the screen
    let s = at("edit/ui.yaml", "Edit.save", 0, 1);
    assert!(s.contains("- ja: 保存する\n- tr: Kaydet\n"), "{s}");

    // a domain action, from the flow: its title, route, who may (the policies in the other file), its refusals from both
    let s = at("edit/flow.yaml", "action: saveNote", 0, 8);
    assert!(s.starts_with("**action** `saveNote` · domain `notes.api`\n"), "{s}");
    for part in [
        "Notu kaydeder\n\nkişi Kaydet'e basınca, 'tırnak' içinde # değil\n",
        "`PUT /notes/{id}` · needs `session` · returns `Note`",
        "**Who may**\n- `owner` with `session`, where notu yazan kişi\n- `admin`\n",
        "**Refusals**\n- `CONFLICT` `409`: Not başka yerde değişti\n- `NOT_YOURS` `403` · redirect `never`: başkasının notu 日本\n- `TOO_LONG` `422`\n",
        "Given in `api/domain.yaml`, `api/policies.yaml`.",
    ] {
        assert!(s.contains(part), "{part} in {s}");
    }
    // the same from the failure that names it
    assert_eq!(at("edit/flow.yaml", "from: saveNote", 0, 6), s);

    // an entity, from where an action returns it: its fields, a reference, a sensitivity
    let s = at("api/domain.yaml", "returns: Note", 0, 9);
    for part in ["Bir not", "Key `id`.", "- `body` string (personal)", "- `owner` string → `Owner`"] {
        assert!(s.contains(part), "{part} in {s}");
    }
    // an invariant
    let s = at("api/domain.yaml", "one-owner", 0, 0);
    assert!(s.contains("Her notun bir sahibi var") && s.contains("`RFC 0 §1`"), "{s}");
    // a page and a frame
    let s = at("nav/nav.yaml", "frame: site", 0, 7);
    assert!(s.starts_with("**frame** `site` · nav `notes.nav`\n") && s.contains("Site 日本"), "{s}");
    let s = at("nav/nav.yaml", "home:", 0, 0);
    assert!(s.contains("Ana sayfa") && s.contains("`/` · in frame `site`"), "{s}");
    // a flow by id, a domain by id
    let s = at("edit/ui.yaml", "flow: notes.edit", 0, 7);
    assert!(
        s.contains("Notu düzenle") && s.contains("Kişi notunu düzenler") && s.contains("Status `proposed`."),
        "{s}"
    );
    let s = at("edit/flow.yaml", "domain: notes.api", 0, 9);
    assert!(s.starts_with("**domain** `notes.api`\n") && s.contains("Notlar"), "{s}");
}

#[test]
fn a_name_given_nowhere_says_so_and_a_buffer_is_read_as_it_is() {
    let mut ws = made_up();
    let flow = file("edit/flow.yaml");
    let mut t0 = T0::new();
    let mut index = Index::new();
    index.read_all(&mut t0, &ws.snapshot());
    // the state is given another title in the buffer: hover reads the buffer, not the disk
    let edited = FLOW.replace("title: Notu düzenliyor", "title: Yazıyor 日本");
    ws.open(&flow, edited.as_str(), 1);
    let snap = ws.snapshot();
    index.set(&flow, t0.symbols(&snap, &flow));
    let s = said(&index, &mut t0, &snap, "edit/ui.yaml", "in: [düzenliyor]", 0, 6);
    assert!(s.contains("Yazıyor 日本") && !s.contains("Notu düzenliyor"), "{s}");
    // a state misspelt in a screen
    let ui = file("edit/ui.yaml");
    ws.open(&ui, UI.replace("in: [düzenliyor]", "in: [düzenleniyor]").as_str(), 1);
    let snap = ws.snapshot();
    index.set(&ui, t0.symbols(&snap, &ui));
    let s = said(&index, &mut t0, &snap, "edit/ui.yaml", "düzenleniyor", 0, 0);
    assert_eq!(s, "**state** `düzenleniyor`\n\nGiven nowhere in this flow.\n");
    // nothing where no name is
    assert_eq!(hover(&index, &mut t0, &snap, &flow, 0), None);
}
