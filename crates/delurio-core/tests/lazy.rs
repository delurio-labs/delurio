// The lazy walk (SPEC.md §2, A starting value read only where it is needed) against the walk of every start.

// a file read here returns the crate's error as it is, not boxed, as the crate does
#![allow(clippy::result_large_err)]

use std::path::Path;
use std::time::Instant;

use delurio_core::check::{check_flow_folder, check_flow_walked, graph_dirs};
use delurio_core::graph::load;
use delurio_core::lazy::Lazy;
use delurio_core::model::Model;
use delurio_core::screen_only::screen_only;
use delurio_core::story::steps_by_events;

/// how large each flow's lazy walk is, beside the walk of every start: DELURIO_LAZY_DIRS (folders, `:` between them)
#[test]
#[ignore]
fn sizes() {
    let Ok(dirs) = std::env::var("DELURIO_LAZY_DIRS") else { return };
    let every = std::env::var("DELURIO_LAZY_EVERY").is_ok();
    for root in dirs.split(':') {
        for dir in graph_dirs(root) {
            let Ok(g) = load(&dir) else { continue };
            if g.flow.is_null() || !Path::new(&dir).join("flow.yaml").exists() {
                continue;
            }
            let m = Model::new(g.flow.clone());
            let tutorial = std::fs::read_to_string(Path::new(&dir).join("tutorial.yaml")).ok();
            let fold = screen_only(&g, &m, tutorial.as_deref());
            let t = Instant::now();
            let lazy = Lazy::walk(&m, &fold);
            let lt = t.elapsed();
            let (pairs, starts, is_lazy) = lazy.as_ref().map_or((0, 0, false), |l| (l.len(), l.ex.starts, l.is_lazy()));
            let mut line = format!("{dir}: lazy {pairs} pairs, {starts} starts, lazy={is_lazy}, {lt:.2?}");
            if every {
                let t = Instant::now();
                let e = Lazy::every(&m, &fold);
                line += &format!(
                    "; every {} pairs, {} starts, {:.2?}",
                    e.as_ref().map_or(0, |e| e.len()),
                    e.as_ref().map_or(0, |e| e.ex.starts),
                    t.elapsed()
                );
            }
            println!("{line}");
        }
    }
}

/// a flow whose starting values are read late, by one guard three steps in, by an `always` rule, by an assertion only,
/// by what a transition gives the flow it starts, and by the screens; its main story names one and reads another
const PLANS_FLOW: &str = "schema: delurio-graph/0
kind: flow
id: plans
status: proposed
title: Plans
ui: plans
context:
  plan: { values: [free, team, pro], initial: any }
  seats: { values: [one, few, many], initial: any }
  paid: { values: [false, true], initial: any }
  region: { values: [eu, us, asia], initial: any }
  note: { values: [none, some], initial: any }
effects:
  pay: { set: { paid: true } }
  grow: { set: { seats: many } }
initial: start
states:
  start:
    title: Start
    on:
      NEXT: review
  review:
    title: Review
    on:
      NEXT:
        - { guard: \"plan == 'pro'\", target: billing }
        - { target: done }
  billing:
    title: Billing
    on:
      PAY: { target: billed, effect: [pay], starts: { flow: invoice, given: { tier: plan, where: region } } }
      GROW: { guard: \"seats != 'many'\", target: billing, effect: [grow] }
  billed:
    title: Billed
    always:
      - { guard: \"region == 'asia' and seats == 'many'\", target: held }
      - { target: done }
  held:
    title: Held
    on:
      RELEASE: { guard: \"paid\", target: done }
  done: { type: final, redirect: success, title: Done }
main:
  given: { plan: pro }
  events: [NEXT, NEXT, PAY]
assertions:
  - { id: noFreeHeld, never: \"state == 'held' and plan == 'free'\" }
  - { id: asiaHeld, never: \"state == 'held' and region == 'asia'\" }
  - { id: noteOnly, never: \"state == 'done' and note == 'some'\" }
";

const PLANS_UI: &str = "schema: delurio-graph/0
kind: ui
id: plans
flow: plans
status: proposed
catalog: catalog/en.json
nodes:
  page: { type: page, component: Page, role: main, name: { literal: Plans }, in: [start, review, billing, held] }
  next: { type: action, component: Button, role: button, text: { literal: Next }, in: [start, review], emits: NEXT }
  pay: { type: action, component: Button, role: button, text: { literal: Pay }, in: [billing], when: \"seats != 'one'\", emits: PAY }
  grow: { type: action, component: Button, role: button, text: { literal: Grow }, in: [billing], emits: GROW }
  release: { type: action, component: Button, role: button, text: { literal: Release }, in: [held], emits: RELEASE }
  noted: { type: text, component: Text, text: { literal: Noted }, in: [review], when: \"note == 'some'\" }
";

const INVOICE_FLOW: &str = "schema: delurio-graph/0
kind: flow
id: invoice
status: proposed
title: Invoice
context:
  tier: { values: [team, pro], initial: team }
  where: { values: [eu, us], initial: any }
initial: open
states:
  open: { type: final, redirect: success }
";

fn write(dir: &Path, files: &[(&str, &str)]) -> String {
    let _ = std::fs::remove_dir_all(dir);
    for (name, text) in files {
        let file = dir.join(name);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("the folder is made");
        std::fs::write(file, text).expect("the file is written");
    }
    dir.to_string_lossy().to_string()
}

/// the findings `check` gives walking lazily, which must be those of the walk from every start, folded and whole; and
/// whether the lazy walk gave them itself, rather than the walk it falls back to
fn judged(dir: &str) -> (Vec<String>, bool) {
    let mut lazily = false;
    let mut out = Vec::new();
    for fold in [true, false] {
        let found = check_flow_folder(dir, fold);
        let every = check_flow_walked(dir, fold, false);
        assert_eq!(format!("{found:#?}"), format!("{every:#?}"), "{dir}: lazily and from every start (folded: {fold})");
        let g = load(dir).expect("the flow loads");
        let m = Model::new(g.flow.clone());
        lazily = Lazy::walk(&m, &[]).is_ok_and(|lz| lz.is_lazy()) && check_flow_walked(dir, fold, true).is_ok();
        out = match found {
            Ok(found) => found.into_iter().map(|f| format!("{}: {}", f.rule, f.message)).collect(),
            Err(e) => vec![format!("error: {}", e.message)],
        };
    }
    (out, lazily)
}

#[test]
fn starting_values_read_late_are_judged_as_every_start_judges_them() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lazy-plans").join("graphs");
    let invoice = root.join("invoice").to_string_lossy().to_string();
    let _ = write(Path::new(&invoice), &[("flow.yaml", INVOICE_FLOW)]);
    let dir = root.join("plans");
    let d = write(&dir, &[("flow.yaml", PLANS_FLOW), ("ui.yaml", PLANS_UI), ("catalog/en.json", "{}\n")]);
    let (found, lazily) = judged(&d);
    assert!(lazily, "the lazy walk checks it itself");
    let has = |s: &str| found.iter().any(|f| f.contains(s));
    // read only by an assertion, read by an `always` rule two steps after a guard read another
    assert!(has("noteOnly"), "{found:#?}");
    assert!(has("asiaHeld"), "{found:#?}");
    assert!(!has("noFreeHeld"), "{found:#?}");
    // what the transition gives the flow it starts, read from a value no guard read on the way
    assert!(has("tier = team, and here it would be pro"), "{found:#?}");
    assert!(has("where would be \"asia\""), "{found:#?}");

    // the main story names a value the walk cannot take: the check says so, as it does over every start
    let no_main = PLANS_FLOW.replace("given: { plan: pro }", "given: { plan: free }");
    let d = write(&dir, &[("flow.yaml", &no_main), ("ui.yaml", PLANS_UI), ("catalog/en.json", "{}\n")]);
    let (found, _) = judged(&d);
    assert!(found.iter().any(|f| f.contains("main")), "{found:#?}");
    // a main story with no `given` walks from the first start it can, its values read where the walk reads them
    let bare =
        PLANS_FLOW.replace("main:\n  given: { plan: pro }\n  events: [NEXT, NEXT, PAY]\n", "main: [NEXT, NEXT, PAY]\n");
    let d = write(&dir, &[("flow.yaml", &bare), ("ui.yaml", PLANS_UI), ("catalog/en.json", "{}\n")]);
    let _ = judged(&d);
    // a value the main story's `given` names that is no value of its variable
    let wrong = PLANS_FLOW.replace("given: { plan: pro }", "given: { plan: gold }");
    let d = write(&dir, &[("flow.yaml", &wrong), ("ui.yaml", PLANS_UI), ("catalog/en.json", "{}\n")]);
    let _ = judged(&d);
    // a guard that throws on a value read late: the walk from every start says where, and the lazy walk gives way to it
    let throws = PLANS_FLOW.replace("guard: \"paid\"", "guard: \"paid and nowhere\"");
    let d = write(&dir, &[("flow.yaml", &throws), ("ui.yaml", PLANS_UI), ("catalog/en.json", "{}\n")]);
    let (found, _) = judged(&d);
    assert_eq!(found, ["error: unknown name \"nowhere\" (state held)"]);
}

/// the main story `steps_by_events` walks: from the first start, in their order, that `given` fits and the events
/// walk, read lazily; the same as walking from every start in turn, each a flow of its own that begins there
#[test]
fn the_main_story_starts_where_every_start_read_in_turn_starts_it() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lazy-main");
    let story = |flow: &str| -> String {
        let d = write(&root, &[("flow.yaml", flow)]);
        let g = load(&d).expect("the flow loads");
        let m = Model::new(g.flow.clone());
        format!("{:?}", steps_by_events(&m, g.flow().main().expect("a main story")))
    };
    let vars: [(&str, &[&str]); 5] = [
        ("plan", &["free", "team", "pro"]),
        ("seats", &["one", "few", "many"]),
        ("paid", &["false", "true"]),
        ("region", &["eu", "us", "asia"]),
        ("note", &["none", "some"]),
    ];
    for main in [
        "main:\n  given: { plan: pro }\n  events: [NEXT, NEXT, PAY]\n",
        "main:\n  given: { plan: pro, region: asia }\n  events: [NEXT, NEXT, PAY, RELEASE]\n",
        "main:\n  given: { region: asia }\n  events: [NEXT, NEXT, GROW, PAY, RELEASE]\n",
        "main: [NEXT, NEXT, PAY, RELEASE]\n",
        "main: [NEXT, NEXT]\n",
        "main:\n  given: { plan: team }\n  events: [NEXT, NEXT, PAY]\n",
        "main:\n  given: { plan: gold }\n  events: [NEXT]\n",
    ] {
        let flow = PLANS_FLOW.replace("main:\n  given: { plan: pro }\n  events: [NEXT, NEXT, PAY]\n", main);
        let lazily = story(&flow);
        // every start in turn, the first variable slowest: the first whose story is walked, or fails, is the story
        let given: Vec<(&str, &str)> = main
            .split_once("given: { ")
            .map(|(_, rest)| rest.split_once(" }").expect("a map").0)
            .map(|g| g.split(", ").map(|kv| kv.split_once(": ").expect("a pair")).collect())
            .unwrap_or_default();
        let mut every = "Ok(None)".to_string();
        let total: usize = vars.iter().map(|(_, v)| v.len()).product();
        for k in 0..total {
            let mut fixed = flow.clone();
            let mut rest = k;
            let mut fits = true;
            let mut picked = Vec::new();
            for (name, values) in vars.iter().rev() {
                picked.push((*name, values[rest % values.len()]));
                rest /= values.len();
            }
            for (name, value) in picked {
                if given.iter().any(|(g, v)| *g == name && *v != value) {
                    fits = false;
                }
                let line = format!("  {name}: {{ values: [");
                let at = fixed.find(&line).expect("the variable");
                let end = at + fixed[at..].find("initial: any").expect("any");
                fixed.replace_range(end..end + "initial: any".len(), &format!("initial: {value}"));
            }
            if !fits || given.iter().any(|(g, _)| !vars.iter().any(|(n, _)| n == g)) {
                continue;
            }
            let one = story(&fixed);
            if one != "Ok(None)" {
                every = one;
                break;
            }
        }
        assert_eq!(lazily, every, "{main}");
    }
}
