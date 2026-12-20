// A folder's parts and what each reads (`delurio_check::plan`): a file's part, and a part's reads, on the examples and
// on a folder with Turkish and Japanese names; and a part's check given its reads alone finds what it finds on the
// whole folder, with an editor's buffer over it or not (S1 §3 measured it on the panel's units: 47 of 47). Run by hand
// on the folder DELURIO_K6_ROOT names (delurio's own graphs: some minutes and some GB).

use std::sync::Arc;

use delurio_check::plan::{Only, Part, Plan};
use delurio_core::check::{CheckResult, Report};
use delurio_core::nodepath::normalize;
use delurio_core::sources::{Disk, Overlay, Sources};
use delurio_core::units::{WhyWhole, check_shared, check_unit};

fn repository() -> String {
    normalize(&format!("{}/../..", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string()
}

fn example(name: &str) -> String {
    format!("{}/examples/{name}", repository())
}

fn disk() -> Arc<dyn Sources> {
    Arc::new(Disk)
}

/// a folder of its own under the system's temporary one, made of `files` (path, text)
fn folder(name: &str, files: &[(&str, &str)]) -> String {
    let root = std::env::temp_dir().join(format!("delurio-check-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in files {
        let at = root.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    root.to_string_lossy().into_owned()
}

const FLOW: &str = "schema: delurio-graph/0\nkind: flow\nid: a.b\ninitial: s\nstates:\n  s: { type: final }\n";

#[test]
fn a_file_is_of_its_unit_the_shared_files_or_none() {
    let root = example("notes");
    let plan = Plan::of(&root, &disk());
    assert_eq!(plan.whole, None);
    let units: Vec<String> = ["archive", "edit", "restore"].iter().map(|u| format!("{root}/{u}")).collect();
    assert_eq!(&*plan.units, units.as_slice());
    assert_eq!(plan.part_of(&format!("{root}/edit/ui.yaml")), Some(Part::Unit(format!("{root}/edit"))));
    assert_eq!(plan.part_of(&format!("{root}/edit/catalog/en.json")), Some(Part::Unit(format!("{root}/edit"))));
    assert_eq!(plan.part_of(&format!("{root}/kit/kit.yaml")), Some(Part::Shared));
    assert_eq!(plan.part_of(&format!("{root}/needs.gaps.yaml")), Some(Part::Shared));
    assert_eq!(plan.part_of(&format!("{root}/edit/../domain/note.yaml")), Some(Part::Shared));
    assert_eq!(plan.part_of(&example("members/flow.yaml")), None);
    // a graph at the folder's root: checked whole, every file its part
    let members = Plan::of(&example("members"), &disk());
    assert_eq!(members.whole, Some(WhyWhole::GraphAtRoot));
    assert_eq!(members.part_of(&example("members/ui.yaml")), Some(Part::Whole));
    assert!(members.reads(&Part::Whole, &disk()).everything());
}

#[test]
fn a_unit_reads_its_files_the_shared_ones_and_what_its_screens_name() {
    let root = example("notes");
    let plan = Plan::of(&root, &disk());
    let edit = plan.reads(&Part::Unit(format!("{root}/edit")), &disk());
    assert!(!edit.everything());
    assert_eq!(edit.units(), [format!("{root}/edit").as_str()]);
    for read in ["edit/flow.yaml", "edit/catalog/en.json", "kit/kit.css", "domain/domain.yaml", "needs.gaps.yaml"] {
        assert!(edit.holds(&format!("{root}/{read}")), "{read}");
    }
    assert!(!edit.holds(&format!("{root}/restore/flow.yaml")));
    // outside the folder: the project's file, the application's code
    assert!(edit.holds(&format!("{}/delurio.yaml", repository())));
    let shared = plan.reads(&Part::Shared, &disk());
    assert!(shared.holds(&format!("{root}/restore/needs.yaml")));
    assert!(shared.holds(&format!("{root}/restore/flow.yaml")));
    assert!(!shared.holds(&format!("{root}/restore/binding.yaml")));
    assert!(shared.holds(&format!("{root}/kit/tokens.json")));
}

#[test]
fn a_screen_reads_the_unit_it_takes_its_catalog_from_and_starts_reads_every_flow() {
    let root = folder(
        "names",
        &[
            ("düzenle/flow.yaml", FLOW),
            ("düzenle/ui.yaml", "kind: ui\ncatalog: ../日本語/catalog/en.json\nkit: ../şablon\n"),
            ("日本語/flow.yaml", FLOW),
            ("日本語/catalog/en.json", "{}"),
            ("şablon/kit.yaml", "kind: kit\n"),
            ("başla/flow.yaml", &format!("{FLOW}    starts: {{ flow: a.b }}\n")),
            ("İndir/flow.yaml", FLOW),
            ("İndir/ui.yaml", "kind: ui\ncatalog: [\n"),
            ("yol/nav.yaml", "kind: nav\n"),
            ("viz/flow.yaml", FLOW),
            ("domain.yaml", "kind: domain\n"),
        ],
    );
    let plan = Plan::of(&root, &disk());
    let names: Vec<String> = plan.units.iter().map(|u| u[root.len() + 1..].to_string()).collect();
    // in the checker's order (bytes); viz is a folder the check does not look into
    assert_eq!(names, ["başla", "düzenle", "yol", "İndir", "日本語"]);
    let unit = |name: &str| Part::Unit(format!("{root}/{name}"));
    let at = |path: &str| format!("{root}/{path}");

    let düzenle = plan.reads(&unit("düzenle"), &disk());
    assert_eq!(düzenle.units(), [at("düzenle").as_str(), at("日本語").as_str()]);
    assert!(düzenle.holds(&at("日本語/catalog/en.json")) && düzenle.holds(&at("日本語/flow.yaml")));
    // a kit of no unit is a shared file, read by every unit
    assert!(düzenle.holds(&at("şablon/kit.yaml")) && düzenle.holds(&at("domain.yaml")));
    assert!(!düzenle.holds(&at("başla/flow.yaml")) && !düzenle.starts());

    let başla = plan.reads(&unit("başla"), &disk());
    assert!(başla.starts());
    assert!(başla.holds(&at("日本語/flow.yaml")) && başla.holds(&at("düzenle/flow.yaml")));
    assert!(!başla.holds(&at("日本語/catalog/en.json")) && !başla.holds(&at("düzenle/ui.yaml")));

    // a ui.yaml this does not read, and a navigation graph: every file
    assert!(plan.reads(&unit("İndir"), &disk()).everything());
    assert!(plan.reads(&unit("yol"), &disk()).everything());

    // a buffer the editor has not saved is read as the file: the catalog moved to another unit
    let mut over = Overlay::on_disk();
    over.put(&at("düzenle/ui.yaml"), "kind: ui\ncatalog: ../İndir/en.json\n");
    let over: Arc<dyn Sources> = Arc::new(over);
    assert_eq!(plan.reads(&unit("düzenle"), &over).units(), [at("düzenle").as_str(), at("İndir").as_str()]);
    let _ = std::fs::remove_dir_all(&root);
}

/// the stack a check runs on, as the CLI's threads have it
const STACK: usize = 256 * 1024 * 1024;

fn deep<T: Send>(run: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, run).unwrap().join().unwrap())
}

fn lines(results: &[CheckResult]) -> Vec<String> {
    results.iter().map(|r| format!("{}:{}:{}: {} [{}]", r.file, r.line, r.column, r.message, r.rule)).collect()
}

/// each part's check through its reads alone, held to its check through `sources`; the parts so held
fn reads_suffice(root: &str, app: Option<&str>, sources: &Arc<dyn Sources>, threads: usize) -> usize {
    let plan = Plan::of(root, sources);
    assert_eq!(plan.whole, None, "{root} is checked whole");
    let mut parts: Vec<Part> = plan.units.iter().map(|u| Part::Unit(u.clone())).collect();
    parts.push(Part::Shared);
    let check = |part: &Part, through: &Arc<dyn Sources>| -> Report {
        match part {
            Part::Unit(unit) => check_unit(unit, app, through),
            _ => check_shared(&plan.root, &plan.units, app, through),
        }
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            let (next, parts, plan, check) = (&next, &parts, &plan, &check);
            std::thread::Builder::new()
                .stack_size(STACK)
                .spawn_scoped(s, move || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let Some(part) = parts.get(i) else { break };
                        let only: Arc<dyn Sources> = Arc::new(Only::new(sources.clone(), plan.reads(part, sources)));
                        let (whole, alone) = (check(part, sources), check(part, &only));
                        assert_eq!(lines(&alone.results), lines(&whole.results), "{part:?}");
                        assert_eq!(alone, whole, "{part:?}");
                        eprintln!("{part:?}: {} findings, the same", whole.results.len());
                    }
                })
                .unwrap();
        }
    });
    parts.len()
}

#[test]
fn a_part_checked_on_its_reads_alone_finds_what_it_finds_on_the_folder() {
    let root = example("notes");
    let app = Some(root.as_str());
    assert_eq!(deep(|| reads_suffice(&root, None, &disk(), 1)), 4);
    assert_eq!(deep(|| reads_suffice(&root, app, &disk(), 1)), 4);
    // with an edit in a buffer: a catalog key taken out, a state nothing reaches, a domain file changed
    for (file, from, to) in [
        ("edit/catalog/en.json", "\"", "\"x"),
        ("archive/flow.yaml", "states:\n", "states:\n  lost: { type: final }\n"),
        ("domain/note.yaml", "kind:", "# ğ 日本語\nkind:"),
    ] {
        let path = format!("{root}/{file}");
        let text = std::fs::read_to_string(&path).unwrap().replacen(from, to, 1);
        let mut over = Overlay::on_disk();
        over.put(&path, text);
        let over: Arc<dyn Sources> = Arc::new(over);
        assert_eq!(deep(|| reads_suffice(&root, app, &over, 1)), 4, "{file}");
    }
}

/// by hand: `DELURIO_K6_ROOT=<graphs> [DELURIO_K6_APP=<repository>] [DELURIO_K6_THREADS=<n>] cargo test --release -p
/// delurio-check --test plan -- --ignored --nocapture`
#[test]
#[ignore = "a folder named by DELURIO_K6_ROOT, by hand"]
fn reads_suffice_on_a_folder_by_hand() {
    let root = std::env::var("DELURIO_K6_ROOT").expect("DELURIO_K6_ROOT");
    let app = std::env::var("DELURIO_K6_APP").ok();
    let threads = std::env::var("DELURIO_K6_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(4);
    let started = std::time::Instant::now();
    let parts = reads_suffice(&root, app.as_deref(), &disk(), threads);
    eprintln!("{parts} parts, each the same on its reads alone, in {:?}", started.elapsed());
}
