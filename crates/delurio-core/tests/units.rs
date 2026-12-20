// A folder checked in parts gives what its whole check gives (`delurio_core::units`): each unit's findings on its own
// files are the whole check's on them, every finding a unit gives on another's files the whole check gives too, and
// the units' and the shared files' findings put together are the whole check's, finding for finding and in order. On
// the examples as they are and after an edit of each kind, laid as an editor's buffer over the disk, with the
// application's code and without it; and, run by hand, on the folder DELURIO_K6_ROOT names (delurio's own graphs: some
// minutes and some GB).

use std::sync::Arc;

use delurio_core::check::{CheckResult, Report, check_folders};
use delurio_core::nodepath::{normalize, resolve1};
use delurio_core::sources::{self, Disk, Overlay, Sources};
use delurio_core::units::{Partition, WhyWhole, check_shared, check_unit, merge, partition, unit_of};

/// the repository's root, where the examples' evidence names the application's files from
fn repository() -> String {
    normalize(&format!("{}/../..", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string()
}

fn example(name: &str) -> String {
    format!("{}/examples/{name}", repository())
}

/// the stack a check runs on, as the CLI's threads have it: a deep YAML file or expression recurses
const STACK: usize = 256 * 1024 * 1024;

/// `run` on a thread with a check's stack
fn deep<T: Send>(run: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, run).unwrap().join().unwrap())
}

/// a folder whose parts were held to its whole check: its units, and the whole check
struct Held {
    units: Vec<String>,
    whole: Report,
}

/// the parts of `root`, read through `sources`, held to its whole check; `threads` units are checked at once
fn holds(root: &str, app: Option<&str>, sources: &Arc<dyn Sources>, threads: usize) -> Held {
    let whole = deep(|| sources::reading(sources.clone(), || check_folders(&[root.to_string()], app)));
    let Partition::Units { units, .. } = partition(root, sources) else {
        panic!("{root} is checked whole: {:?}", partition(root, sources))
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found: std::sync::Mutex<Vec<Option<Report>>> = std::sync::Mutex::new(units.iter().map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            let (next, found, units) = (&next, &found, &units);
            std::thread::Builder::new()
                .stack_size(STACK)
                .spawn_scoped(s, move || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let Some(unit) = units.get(i) else { break };
                        let report = check_unit(unit, app, sources);
                        found.lock().unwrap()[i] = Some(report);
                    }
                })
                .unwrap();
        }
    });
    let found: Vec<Report> = found.into_inner().unwrap().into_iter().map(Option::unwrap).collect();
    let on = |results: &[CheckResult], unit: &str| -> Vec<CheckResult> {
        results.iter().filter(|r| unit_of(&r.file, &units) == Some(unit)).cloned().collect()
    };
    for (unit, report) in units.iter().zip(&found) {
        assert_eq!(on(&report.results, unit), on(&whole.results, unit), "{unit}: its findings on its own files");
        for r in report.results.iter().filter(|r| unit_of(&r.file, &units) != Some(unit.as_str())) {
            assert!(whole.results.contains(r), "{unit} gives on another's file what the whole check does not: {r:?}");
        }
    }
    assert_eq!(whole.broken, found.iter().any(|r| r.broken), "{root}: a graph that cannot be loaded is a unit's");
    let shared = deep(|| check_shared(root, &units, app, sources));
    let mut parts: Vec<&[CheckResult]> = found.iter().map(|r| r.results.as_slice()).collect();
    parts.push(&shared.results);
    let merged = merge(&parts);
    if merged != whole.results {
        let missing: Vec<&CheckResult> = whole.results.iter().filter(|r| !merged.contains(r)).collect();
        let extra: Vec<&CheckResult> = merged.iter().filter(|r| !whole.results.contains(r)).collect();
        panic!(
            "{root}: the parts put together give {} findings, the whole check {}\nmissing: {missing:#?}\nextra: {extra:#?}",
            merged.len(),
            whole.results.len()
        );
    }
    Held { units, whole }
}

fn disk() -> Arc<dyn Sources> {
    Arc::new(Disk)
}

/// an editor's buffer: a file's path and its text (None: deleted in the editor)
type Buffer = (String, Option<String>);

/// the disk with the buffers `edits` gives over it
fn buffers(edits: &[Buffer]) -> Arc<dyn Sources> {
    let mut o = Overlay::on_disk();
    for (path, text) in edits {
        match text {
            Some(text) => o.put(path, text.as_str()),
            None => o.delete(path),
        }
    }
    Arc::new(o)
}

fn text(path: &str) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// the text of `path` with `from` written as `to`, once; `from` must be there
fn edited(path: &str, from: &str, to: &str) -> Buffer {
    let was = text(path);
    assert!(was.contains(from), "{path} holds {from:?}");
    (path.to_string(), Some(was.replacen(from, to, 1)))
}

fn rules(report: &Report) -> Vec<&str> {
    let mut rules: Vec<&str> = report.results.iter().map(|r| r.rule.as_str()).collect();
    rules.dedup();
    rules
}

#[test]
fn how_each_example_is_split() {
    let units = |root: &str| match partition(root, &disk()) {
        Partition::Units { units, .. } => {
            units.iter().map(|u| u.strip_prefix(&format!("{root}/")).unwrap().to_string()).collect::<Vec<_>>()
        }
        whole => panic!("{root}: {whole:?}"),
    };
    assert_eq!(units(&example("notes")), ["archive", "edit", "restore"]);
    assert_eq!(units(&example("payment-bridge")), ["pay"]);
    for one in ["members", "qauth-authorize", "sign-out"] {
        assert_eq!(partition(&example(one), &disk()), Partition::Whole(WhyWhole::GraphAtRoot), "{one}");
    }
    // the examples together: members keeps its domain in its own folder
    assert_eq!(
        partition(&format!("{}/examples", repository()), &disk()),
        Partition::Whole(WhyWhole::DomainInUnit(example("members/domain.yaml")))
    );
    // a gaps file inside a unit, and a folder with no graph
    let gaps = buffers(&[(example("notes/edit/needs.gaps.yaml"), Some(text(&example("notes/needs.gaps.yaml"))))]);
    assert_eq!(
        partition(&example("notes"), &gaps),
        Partition::Whole(WhyWhole::GapsInUnit(example("notes/edit/needs.gaps.yaml")))
    );
    assert_eq!(partition(&example("notes/app"), &disk()), Partition::Whole(WhyWhole::NoGraph));
    // a flow only in a buffer is a unit, under a Turkish and Japanese name
    let fresh = buffers(&[(
        example("notes/ğüşıİ 日本語/flow.yaml"),
        Some(
            "schema: delurio-graph/0\nkind: flow\nid: example.yeni\ninitial: a\nstates:\n  a: { type: final }\n".into(),
        ),
    )]);
    assert_eq!(
        partition(&example("notes"), &fresh),
        Partition::Units {
            root: example("notes"),
            units: ["archive", "edit", "restore", "ğüşıİ 日本語"].map(|u| example(&format!("notes/{u}"))).into()
        }
    );
}

#[test]
fn the_parts_of_the_examples_are_their_whole_check() {
    let repo = repository();
    for app in [None, Some(repo.as_str())] {
        for root in ["notes", "payment-bridge"] {
            let held = holds(&example(root), app, &disk(), 2);
            assert!(!held.units.is_empty());
        }
    }
    // notes has findings to hold only once the application's code is missing: its needs' evidence, unread
    let held = holds(&example("notes"), Some("/nowhere"), &disk(), 2);
    assert!(rules(&held.whole).contains(&"evidence-unresolved"), "{:?}", rules(&held.whole));
}

#[test]
fn the_parts_hold_after_an_edit_of_each_kind() {
    let notes = example("notes");
    let at = |file: &str| format!("{notes}/{file}");
    let repo = repository();
    // what is edited, the buffers, and a rule the edit gives
    let edits: Vec<(&str, Vec<Buffer>, &str)> = vec![
        // a flow's file breaks its schema
        ("schema", vec![edited(&at("edit/flow.yaml"), "title: Edit a note\n", "title: Edit a note\nbaşlık: 日本語\n")], "schema"),
        // a state nothing reaches
        (
            "unreachable",
            vec![edited(&at("edit/flow.yaml"), "states:\n  editing:\n", "states:\n  yalnız:\n    title: Kimse gelmez ğ\n    on: { SAVE: saving }\n  editing:\n")],
            "state-unreachable",
        ),
        // a catalog key the screens use, taken out
        ("catalog", vec![edited(&at("edit/catalog/en.json"), "  \"Edit.save\": \"Save\",\n", "")], "catalog-key-missing"),
        // a gap met: its need no longer says it is missing, and the gaps file (shared) still lists it
        (
            "gap met",
            vec![edited(
                &at("restore/needs.yaml"),
                "      - node: keptFor\n    missing: archived notes are not erased yet; the second phase erases them after NOTES_KEEP_ARCHIVED_DAYS\n",
                "      - node: keptFor\n      - test: examples/notes/app/notes.test.js\n        name: restores an archived note\n",
            )],
            "gap-met",
        ),
        // the flow's id: its needs no longer match it, and the gaps file names a flow that is gone
        ("id", vec![edited(&at("restore/flow.yaml"), "id: example.restoreNote\n", "id: example.geriAl日本\n")], "gap-unknown"),
        // the gaps file (shared) lists a need that is none
        ("gaps", vec![edited(&at("needs.gaps.yaml"), "[says-when-it-is-erased]", "[says-when-it-is-erased, yok-böyle-bir-şey]")], "gap-unknown"),
        // the domain (shared): its title given in both of its files
        ("domain", vec![edited(&at("domain/note.yaml"), "id: example.notes\n", "id: example.notes\ntitle: Notlar 日本語\n")], "domain-twice"),
        // the kit (shared): a component it no longer covers, found by each flow that draws with it
        ("kit", vec![edited(&at("kit/kit.yaml"), "  Heading:\n", "  Başlık:\n")], "kit-uncovered"),
        // a flow beside a needs.yaml that is not YAML: it cannot be loaded, and the gaps' rules read it as it is
        ("not yaml", vec![(at("restore/flow.yaml"), Some("id: [\n".into()))], "load"),
        // a flow only in a buffer, and one deleted in the editor
        (
            "new and deleted",
            vec![
                (
                    at("ğüşıİ 日本語/flow.yaml"),
                    Some("schema: delurio-graph/0\nkind: flow\nid: example.yeni\ntitle: Yeni 日本語\ninitial: a\nstates:\n  a: { on: { GİT: b } }\n  b: { type: final }\n  c: {}\n".into()),
                ),
                (at("archive/flow.yaml"), None),
            ],
            "state-unreachable",
        ),
    ];
    for (what, edit, rule) in edits {
        for app in [None, Some(repo.as_str())] {
            let held = holds(&notes, app, &buffers(&edit), 2);
            assert!(rules(&held.whole).contains(&rule), "{what}: the edit gives {rule}: {:?}", rules(&held.whole));
        }
    }
    // the disk is as it was
    assert!(text(&at("edit/flow.yaml")).contains("title: Edit a note\nsummary:"));
}

#[test]
fn a_unit_reads_the_buffers() {
    let notes = example("notes");
    let flow = format!("{notes}/edit/flow.yaml");
    let over = buffers(&[edited(&flow, "      SAVE: saving\n", "      SAVE: nowhere\n")]);
    let unit = format!("{notes}/edit");
    let before = deep(|| check_unit(&unit, None, &disk()));
    let after = deep(|| check_unit(&unit, None, &over));
    assert!(!before.broken && after.broken, "{:?}", after.results);
    let load = after.results.iter().find(|r| r.rule == "load").expect("a load finding");
    assert!(load.message.contains("nowhere"), "{load:?}");
    assert_eq!(resolve1(&load.file), flow);
    // and the whole folder's check outside it is the disk's
    assert!(!deep(|| check_folders(std::slice::from_ref(&notes), None)).broken);
}

// delurio's own graphs, or any folder: `DELURIO_K6_ROOT=<folder> [DELURIO_K6_APP=<repository>]
// [DELURIO_K6_THREADS=<n>] cargo test -p delurio-core --release --test units -- --ignored --nocapture`
#[test]
#[ignore = "minutes and GB: run by hand with DELURIO_K6_ROOT"]
fn the_parts_of_a_named_folder_are_its_whole_check() {
    let root = std::env::var("DELURIO_K6_ROOT").expect("DELURIO_K6_ROOT names the folder");
    let app = std::env::var("DELURIO_K6_APP").ok();
    let threads = std::env::var("DELURIO_K6_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(2);
    let started = std::time::Instant::now();
    let held = holds(&resolve1(&root), app.as_deref(), &disk(), threads);
    println!(
        "{root}: {} units and the shared files give the whole check's {} findings ({:.0} s)",
        held.units.len(),
        held.whole.results.len(),
        started.elapsed().as_secs_f64()
    );
}
