// What `check` finds with the variables only the screens read left out of its walk (SPEC.md §2, A variable only the
// screens read) is what it finds walking the whole flow: held on the examples, on flows made at random with such
// variables and with ones that only look like them, and, with DELURIO_FOLD_DIRS (folders, `:` between them), on any
// graphs: `cargo test --release -p delurio-core --test fold -- --ignored`.

// a file read here returns the crate's error as it is, not boxed, as the crate does
#![allow(clippy::result_large_err)]

use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use delurio_core::check::{check_flow_folder, check_flow_walked, graph_dirs};
use delurio_core::graph::load;
use delurio_core::lazy::Lazy;
use delurio_core::modal::Modal;
use delurio_core::model::{Model, explore};
use delurio_core::screen_only::screen_only;

/// the variables a folder's flow folds, by name
fn folded(dir: &str) -> Vec<String> {
    let Ok(g) = load(dir) else { return Vec::new() };
    let m = Model::new(g.flow.clone());
    let tutorial = std::fs::read_to_string(Path::new(dir).join("tutorial.yaml")).ok();
    screen_only(&g, &m, tutorial.as_deref()).into_iter().map(|i| m.vars[i].clone()).collect()
}

/// the findings of a folder folded and whole, each as its text, which must be the same, notes and all; and the modal
/// dialogs and the nodes outside them, as `Modal::of_flow` finds them with the walk folded, the same as over every
/// situation. Whether the graph has a modal dialog with a node outside it that a folded variable decides.
fn same(dir: &str) -> bool {
    let found = format!("{:#?}", check_flow_folder(dir, true));
    let whole = format!("{:#?}", check_flow_folder(dir, false));
    assert_eq!(found, whole, "{dir}: the findings folded and whole");
    // the lazy walk `check` makes finds what the walk from every start apart finds (SPEC.md §2)
    for fold in [true, false] {
        let every = format!("{:#?}", check_flow_walked(dir, fold, false));
        let walked = if fold { &found } else { &whole };
        assert_eq!(*walked, every, "{dir}: the findings walked lazily and from every start (folded: {fold})");
    }
    let Ok(g) = load(dir) else { return false };
    let m = Model::new(g.flow.clone());
    let Ok(ex) = explore(&m, None, None) else { return false };
    let every = Modal::new(&g, &m, &ex);
    let Ok(walked) = Modal::of_flow(&g, &m) else { panic!("{dir}: the flow explores whole, and so folded") };
    assert_eq!(walked.dialogs(), every.dialogs(), "{dir}: the modal dialogs");
    assert_eq!(walked.outside_nodes(), every.outside_nodes(), "{dir}: the nodes outside them");
    let vars = folded(dir);
    !every.dialogs().is_empty()
        && every.outside_nodes().iter().any(|id| {
            g.ui().node(id).and_then(|n| n.when()).is_some_and(|w| vars.iter().any(|v| w.contains(v.as_str())))
        })
}

/// whether `check` reads the folder's flow over a lazy walk, its starting values not read yet left open, and does not
/// fall back to the walk from every start apart
fn walks_lazily(dir: &str) -> bool {
    let Ok(g) = load(dir) else { return false };
    let m = Model::new(g.flow.clone());
    let lazy = Lazy::walk(&m, &[]).is_ok_and(|lz| lz.is_lazy());
    lazy && check_flow_walked(dir, false, true).is_ok()
}

fn examples() -> String {
    format!("{}/../../examples", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn the_examples_are_judged_the_same_folded() {
    let dirs = graph_dirs(&examples());
    assert!(dirs.len() >= 5);
    for d in dirs.iter().filter(|d| Path::new(d).join("flow.yaml").exists()) {
        same(d);
    }
}

/// xorshift64*: the same flows on every run
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    /// true one time in `n`
    fn one_in(&mut self, n: u64) -> bool {
        self.next().is_multiple_of(n)
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[(self.next() % xs.len() as u64) as usize]
    }
}

const PLAIN_GUARDS: [&str; 5] = ["a == 'y'", "b", "not b", "a != 'x' and b", "a == 'z' or not b"];

/// A flow and its screens, made from a seed: `a` and `b` decide where it goes, and each `t<i>` is toggled by its own
/// summary and shown by its own words, as a disclosure is, unless the dice make something else read it or change it.
fn made(seed: u64) -> (String, String) {
    made_with(seed, 4)
}

/// `made`, each variable's starting value open (`initial: any`) one time in `any`
fn made_with(seed: u64, any: u64) -> (String, String) {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let toggles = 1 + (r.next() % 4) as usize;
    let t = |i: usize| format!("t{i}");
    let guard = |r: &mut Rng| -> String {
        let g = r.pick(&PLAIN_GUARDS).to_string();
        if r.one_in(9) { format!("{g} or t{}", r.next() % toggles as u64) } else { g }
    };
    let mut flow =
        String::from("schema: delurio-graph/0\nkind: flow\nid: made\nstatus: proposed\ntitle: Made\ncontext:\n");
    let initial = |r: &mut Rng, fixed: &str| if r.one_in(any) { "any".to_string() } else { fixed.to_string() };
    let _ = writeln!(flow, "  a: {{ values: [x, y, z], initial: {} }}", initial(&mut r, "x"));
    let _ = writeln!(flow, "  b: {{ values: [false, true], initial: {} }}", initial(&mut r, "false"));
    for i in 0..toggles {
        let _ = writeln!(flow, "  {}: {{ values: [false, true], initial: {} }}", t(i), initial(&mut r, "false"));
    }
    flow.push_str("guards:\n  moved: \"a != 'x'\"\neffects:\n  toY: { set: { a: y } }\n  toZ: { set: { a: z } }\n  flipB: { havoc: [b] }\n");
    for i in 0..toggles {
        let _ = writeln!(flow, "  open{i}: {{ set: {{ {}: true }} }}", t(i));
        let _ = writeln!(flow, "  close{i}: {{ set: {{ {}: false }} }}", t(i));
        let _ = writeln!(flow, "  any{i}: {{ havoc: [{}] }}", t(i));
        let _ = writeln!(flow, "  both{i}: {{ set: {{ {}: true, b: true }} }}", t(i));
    }
    flow.push_str("initial: s0\nstates:\n");
    // where each toggle is: one state or two of those a person is in, a step's state now and then
    let hosts: Vec<Vec<&str>> = (0..toggles)
        .map(|_| {
            let mut h = vec![r.pick(&["s0", "s1", "s0"])];
            if r.one_in(3) {
                h.push(r.pick(&["s1", "s3", "s4"]));
            }
            h.dedup();
            h
        })
        .collect();
    let toggle_events = |r: &mut Rng, state: &str| -> String {
        let mut out = String::new();
        for (i, h) in hosts.iter().enumerate() {
            if !h.contains(&state) {
                continue;
            }
            let cond = r.pick(&["", "b", "a != 'z'", "moved"]);
            let and = |x: &str| if cond.is_empty() { x.to_string() } else { format!("{cond} and {x}") };
            let other = if r.one_in(10) { format!(" or t{}", (i + 1) % toggles) } else { String::new() };
            let back = if r.one_in(12) { "s2".to_string() } else { state.to_string() };
            let (open, close) = match r.next() % 12 {
                0 => (format!("both{i}"), format!("close{i}")),
                1 => (format!("any{i}"), format!("close{i}")),
                2 => (format!("open{i}"), format!("close{i}, flipB")),
                _ => (format!("open{i}"), format!("close{i}")),
            };
            let open_guard = and(&format!("not t{i}{other}"));
            let close_guard = if cond.is_empty() { String::new() } else { format!("guard: \"{cond}\", ") };
            let _ = write!(
                out,
                "      TOGGLE{i}:\n        - {{ guard: \"{open_guard}\", target: {state}, effect: [{open}] }}\n        - {{ {close_guard}target: {back}, effect: [{close}] }}\n"
            );
        }
        out
    };
    let g1 = guard(&mut r);
    let g2 = guard(&mut r);
    let g3 = guard(&mut r);
    let _ = write!(
        flow,
        "  s0:\n    title: Start\n    on:\n      GO:\n        - {{ guard: \"{g1}\", target: s1, effect: [toY] }}\n        - {{ target: s2 }}\n      NEXT: {{ target: s3, effect: [flipB] }}\n{}",
        toggle_events(&mut r, "s0")
    );
    let _ = write!(
        flow,
        "  s1:\n    title: One\n    on:\n      BACK: s0\n      GO:\n        - {{ guard: \"{g2}\", target: done }}\n        - {{ target: s4, effect: [toZ] }}\n{}",
        toggle_events(&mut r, "s1")
    );
    flow.push_str("  s2:\n    title: Passing\n    always:\n      - { guard: b, target: s1 }\n      - { target: s0, effect: [toZ] }\n");
    let _ = write!(
        flow,
        "  s3:\n    title: Working\n    invoke: {{ external: work }}\n    on:\n      DONE:\n        - {{ guard: \"{g3}\", target: s1 }}\n        - {{ target: s4 }}\n{}",
        toggle_events(&mut r, "s3")
    );
    let _ = write!(
        flow,
        "  s4:\n    title: Four\n    on:\n      GO: done\n      BACK: {{ target: s0, effect: [flipB] }}\n{}",
        toggle_events(&mut r, "s4")
    );
    flow.push_str("  done: { type: final, title: Done }\n  never: { type: final, title: Never }\n");
    flow.push_str("assertions:\n");
    let _ = writeln!(
        flow,
        "  - {{ id: a1, never: \"state == 's4' and a == 'z' and {}\" }}",
        r.pick(&["b", "not b", "true"])
    );
    let extra = if r.one_in(6) { format!(" and t{}", r.next() % toggles as u64) } else { String::new() };
    let _ = writeln!(flow, "  - {{ id: a2, never: \"state == 'done' and moved{extra}\" }}");

    let mut ui = String::from(
        "schema: delurio-graph/0\nkind: ui\nid: made\nflow: made\nstatus: proposed\ncatalog: catalog/en.json\nlocales: [en]\n",
    );
    let focus_on_words = r.one_in(8);
    if focus_on_words {
        ui.push_str("focus: { s1: words0 }\n");
    } else if r.one_in(2) {
        ui.push_str("focus: { s1: go }\n");
    }
    ui.push_str(
        "nodes:\n  page: { type: page, component: Page, role: main, name: { literal: Page }, in: [s0, s1, s3, s4] }\n",
    );
    let when = |r: &mut Rng| -> String {
        if r.one_in(3) {
            String::new()
        } else {
            let mut w = r.pick(&PLAIN_GUARDS).to_string();
            if r.one_in(10) {
                w = format!("{w} and not t{}", r.next() % toggles as u64);
            }
            format!(", when: \"{w}\"")
        }
    };
    let go_when = when(&mut r);
    let disabled = if r.one_in(2) { ", disabledIn: [s3]" } else { "" };
    let _ = writeln!(
        ui,
        "  go: {{ type: action, component: Button, role: button, text: {{ literal: Go }}, in: [s0, s1, s3, s4]{disabled}{go_when}, emits: GO }}"
    );
    let next_when = when(&mut r);
    let _ = writeln!(
        ui,
        "  next: {{ type: action, component: Button, role: button, text: {{ literal: Next }}, in: [s0, s1]{next_when}, emits: NEXT }}"
    );
    if r.one_in(3) {
        let read = if r.one_in(5) { format!("b and not t{}", r.next() % toggles as u64) } else { "b".to_string() };
        let _ = writeln!(
            ui,
            "  ask: {{ type: page, component: Page, role: dialog, name: {{ literal: Ask }}, in: [s1, s4], when: \"{read}\" }}"
        );
        ui.push_str("  askBack: { type: action, component: Button, role: button, text: { literal: Back }, in: [s1, s4], when: b, emits: BACK }\n");
    }
    for (i, h) in hosts.iter().enumerate() {
        let mut shown: Vec<&str> = h.clone();
        if r.one_in(3) {
            shown.push(r.pick(&["s0", "s1", "s3", "s4"]));
        }
        shown.sort();
        shown.dedup();
        let shown = shown.join(", ");
        let summary_when = when(&mut r);
        let during = if shown.contains("s3") && r.one_in(2) { ", duringStep: true" } else { "" };
        let _ = writeln!(
            ui,
            "  summary{i}: {{ type: action, component: Button, role: button, text: {{ literal: More }}, in: [{shown}]{summary_when}, emits: TOGGLE{i}{during} }}"
        );
        let words_when = match r.next() % 6 {
            0 => format!("t{i} and b"),
            1 => format!("t{i} and t{}", (i + 1) % toggles),
            2 => format!("not t{i} or a == 'y'"),
            _ => format!("t{i}"),
        };
        let _ = writeln!(
            ui,
            "  words{i}: {{ type: text, component: Text, text: {{ literal: Folded }}, in: [{shown}], when: \"{words_when}\" }}"
        );
        if r.one_in(10) {
            // words that read the toggle and can be pressed
            let _ = writeln!(
                ui,
                "  close{i}: {{ type: action, component: Button, role: button, text: {{ literal: Close }}, in: [{shown}], when: t{i}, emits: TOGGLE{i} }}"
            );
        }
    }
    (flow, ui)
}

fn write_made(dir: &Path, seed: u64) {
    write_flow(dir, made(seed));
}

fn write_flow(dir: &Path, (flow, ui): (String, String)) {
    std::fs::create_dir_all(dir.join("catalog")).expect("the folder is made");
    std::fs::write(dir.join("flow.yaml"), flow).expect("flow.yaml is written");
    std::fs::write(dir.join("ui.yaml"), ui).expect("ui.yaml is written");
    std::fs::write(dir.join("catalog/en.json"), "{}\n").expect("the catalog is written");
}

#[test]
fn flows_made_at_random_are_judged_the_same_folded() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fold");
    let _ = std::fs::remove_dir_all(&root);
    let (mut loaded, mut with_fold, mut findings, mut modal, mut lazily) = (0, 0, 0, 0, 0);
    for seed in 0..400u64 {
        let dir = root.join(format!("made-{seed}"));
        write_made(&dir, seed);
        let d = dir.to_string_lossy().to_string();
        if same(&d) {
            modal += 1;
        }
        if let Ok(found) = check_flow_folder(&d, true) {
            loaded += 1;
            findings += found.len();
            if !folded(&d).is_empty() {
                with_fold += 1;
            }
        }
        if walks_lazily(&d) {
            lazily += 1;
        }
    }
    eprintln!(
        "400 flows: {loaded} loaded, {with_fold} with a variable folded, {findings} findings, {modal} with a node outside a modal dialog that a folded variable shows, {lazily} checked on a lazy walk"
    );
    assert!(modal > 10, "{modal} flows with a node outside a modal dialog that a folded variable shows");
    // the dice make most of them load, most of those fold something, and some do not
    assert!(loaded > 300, "{loaded} loaded");
    assert!(with_fold > 150 && with_fold < loaded, "{with_fold} of {loaded} fold");
    assert!(findings > 400, "{findings} findings");
}

/// Flows whose starting values are mostly open, so that the lazy walk `check` makes leaves most of them unread for
/// a while: what it finds is what the walk from every start finds (`same`), and it finds it itself.
#[test]
fn flows_made_with_open_starts_are_judged_the_same_lazily() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lazy-made");
    let _ = std::fs::remove_dir_all(&root);
    let (mut lazily, mut findings) = (0, 0);
    for seed in 1000..1400u64 {
        let dir = root.join(format!("made-{seed}"));
        write_flow(&dir, made_with(seed, 2));
        let d = dir.to_string_lossy().to_string();
        same(&d);
        if walks_lazily(&d) {
            lazily += 1;
            findings += check_flow_folder(&d, true).map_or(0, |f| f.len());
        }
    }
    eprintln!("400 flows with open starts: {lazily} checked on a lazy walk, {findings} findings");
    assert!(lazily > 350, "{lazily} checked on a lazy walk");
    assert!(findings > 1000, "{findings} findings");
}

/// a flow with one disclosure: `opened`, toggled by `more` and read by `folded`'s `when`
const DISCLOSURE_FLOW: &str = "schema: delurio-graph/0
kind: flow
id: disclosure
status: proposed
title: A disclosure
context:
  saving: { values: [false, true], initial: false }
  opened: { values: [false, true], initial: false }
  other: { values: [false, true], initial: false }
effects:
  opened: { set: { opened: true } }
  closed: { set: { opened: false } }
  start: { set: { saving: true } }
  otherOn: { set: { other: true } }
initial: page
states:
  page:
    on:
      TOGGLE:
        - { guard: \"not opened\", target: page, effect: [opened] }
        - { target: page, effect: [closed] }
      OTHER: { target: page, effect: [otherOn] }
      SAVE: { target: saved, effect: [start] }
  saved: { type: final }
";

const DISCLOSURE_UI: &str = "schema: delurio-graph/0
kind: ui
id: disclosure
flow: disclosure
status: proposed
catalog: catalog/en.json
nodes:
  page: { type: page, component: Page, role: main, name: { literal: Page }, in: [page] }
  more: { type: action, component: Button, role: button, text: { literal: More }, in: [page], emits: TOGGLE }
  folded: { type: text, component: Text, text: { literal: Folded }, in: [page], when: \"opened and not other\" }
  save: { type: action, component: Button, role: button, text: { literal: Save }, in: [page], emits: SAVE }
";

fn disclosure(name: &str, flow: &str, ui: &str, tutorial: Option<&str>) -> Vec<String> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fold-disclosure").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("catalog")).expect("the folder is made");
    std::fs::write(dir.join("flow.yaml"), flow).expect("flow.yaml is written");
    std::fs::write(dir.join("ui.yaml"), ui).expect("ui.yaml is written");
    std::fs::write(dir.join("catalog/en.json"), "{}\n").expect("the catalog is written");
    if let Some(t) = tutorial {
        std::fs::write(dir.join("tutorial.yaml"), t).expect("tutorial.yaml is written");
    }
    let d = dir.to_string_lossy().to_string();
    same(&d);
    folded(&d)
}

#[test]
fn a_variable_is_folded_only_where_nothing_but_its_own_toggle_and_passive_words_read_it() {
    let edit = |s: &str, from: &str, to: &str| {
        assert!(s.contains(from), "{from}");
        s.replacen(from, to, 1)
    };
    // `other` is changed by OTHER alone and read only by the words: folded too; `saving` is changed by SAVE, which
    // leaves the page
    assert_eq!(disclosure("plain", DISCLOSURE_FLOW, DISCLOSURE_UI, None), ["opened", "other"]);
    let f = DISCLOSURE_FLOW;
    let u = DISCLOSURE_UI;
    // read by a guard of another transition, by an assertion, by what a node that sends an event shows
    let guarded = edit(
        f,
        "SAVE: { target: saved, effect: [start] }",
        "SAVE: { guard: \"not opened\", target: saved, effect: [start] }",
    );
    assert_eq!(disclosure("guarded", &guarded, u, None), ["other"]);
    let asserted = format!("{f}assertions:\n  - {{ id: x, never: \"state == 'saved' and opened\" }}\n");
    assert_eq!(disclosure("asserted", &asserted, u, None), ["other"]);
    let pressed = edit(u, "in: [page], emits: SAVE", "in: [page], when: opened, emits: SAVE");
    assert_eq!(disclosure("pressed", f, &pressed, None), ["other"]);
    let disabled = edit(u, "in: [page], emits: SAVE", "in: [page], disabledWhen: opened, emits: SAVE");
    assert_eq!(disclosure("disabled", f, &disabled, None), ["other"]);
    // words a modal dialog shows, words that have the focus
    let dialog = edit(
        u,
        "  folded: { type: text, component: Text,",
        "  folded: { type: page, component: Page, role: dialog, name: { literal: D },",
    );
    assert_eq!(disclosure("dialog", f, &dialog, None), Vec::<String>::new());
    let focused = edit(u, "nodes:\n", "focus: { page: folded }\nnodes:\n");
    assert_eq!(disclosure("focused", f, &focused, None), Vec::<String>::new());
    // words a pressed node gives the focus to where it is gone (whenGone)
    let gone = edit(u, "in: [page], emits: SAVE", "in: [page], emits: SAVE, whenGone: [folded]");
    assert_eq!(disclosure("gone", f, &gone, None), Vec::<String>::new());
    // a toggle that leaves its state, that changes another variable too, whose guard may throw, in a step's state
    let leaves = edit(f, "- { target: page, effect: [closed] }", "- { target: saved, effect: [closed] }");
    assert_eq!(disclosure("leaves", &leaves, u, None), ["other"]);
    let two = edit(f, "- { target: page, effect: [closed] }", "- { target: page, effect: [closed, otherOn] }");
    assert_eq!(disclosure("two", &two, u, None), Vec::<String>::new());
    let throws = edit(f, "guard: \"not opened\"", "guard: \"not opened and nowhere\"");
    assert_eq!(disclosure("throws", &throws, u, None), ["other"]);
    let step = edit(f, "  page:\n    on:\n", "  page:\n    invoke: { external: work }\n    on:\n      DONE: page\n");
    assert_eq!(disclosure("step", &step, u, None), Vec::<String>::new());
    // the tutorial names the variable, or the words that read it
    let tutorial = "schema: delurio-graph/0\nkind: tutorial\nflow: disclosure\nsteps:\n  - { press: more }\n";
    assert_eq!(disclosure("tutorial", f, u, Some(tutorial)), ["opened", "other"]);
    let reveals = tutorial.replace("{ press: more }", "{ press: more, reveal: [folded] }");
    assert_eq!(disclosure("reveals", f, u, Some(&reveals)), Vec::<String>::new());
    let given = tutorial.replace("{ press: more }", "{ cut: { state: page, given: { opened: true } } }");
    assert_eq!(disclosure("given", f, u, Some(&given)), ["other"]);
}

#[test]
#[ignore = "reads the folders DELURIO_FOLD_DIRS names"]
fn graphs_named_are_judged_the_same_folded() {
    let Ok(dirs) = std::env::var("DELURIO_FOLD_DIRS") else { return };
    for root in dirs.split(':').filter(|d| !d.is_empty()) {
        for d in graph_dirs(root).iter().filter(|d| Path::new(d).join("flow.yaml").exists()) {
            let vars = folded(d);
            if vars.is_empty() {
                continue;
            }
            let t = Instant::now();
            let folded_out = format!("{:#?}", check_flow_folder(d, true));
            let folded_s = t.elapsed().as_secs_f64();
            let t = Instant::now();
            let whole_out = format!("{:#?}", check_flow_folder(d, false));
            let whole_s = t.elapsed().as_secs_f64();
            eprintln!("{d}: folds {} ({}); folded {folded_s:.2} s, whole {whole_s:.2} s", vars.len(), vars.join(", "));
            assert_eq!(folded_out, whole_out, "{d}: the findings folded and whole");
        }
    }
}
