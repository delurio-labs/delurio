// `delurio __check`, the check an editor runs in a child (delurio-check): given an editor's buffers, it prints what
// `delurio check --format sarif` prints once those buffers are saved, byte for byte and with the same exit code, for a
// unit and the shared files; the whole folder's, on the saved files, what `delurio check` prints; a request it cannot read says so; and a check held to less memory than
// it needs says CHECK_TOO_LARGE with the limit and the setting's name.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use delurio_check::child::{Limit, Outcome, Program, UNIT_MEMORY_SETTING, spawn};
use delurio_check::plan::{Part, Plan};
use delurio_check::request::{Buffers, Request, Settings};
use delurio_core::sources::{Disk, Overlay, Sources};

const BIN: &str = env!("CARGO_BIN_EXE_delurio");

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let at = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &at);
        } else {
            std::fs::copy(entry.path(), at).unwrap();
        }
    }
}

/// a copy of examples/notes of its own, with a name in Turkish and Japanese
fn notes(name: &str) -> String {
    let root =
        std::env::temp_dir().join(format!("delurio-check-child-{name}-{}", std::process::id())).join("notlar-日本語");
    let _ = std::fs::remove_dir_all(root.parent().unwrap());
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/notes"), &root);
    root.to_string_lossy().into_owned()
}

/// `delurio __check` on `request`: its stdout, its stderr, its exit code
fn child(request: &Request) -> (String, String, i32) {
    let mut c = Command::new(BIN)
        .arg("__check")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(&request.to_json()).unwrap();
    let out = c.wait_with_output().unwrap();
    (String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap(), out.status.code().unwrap_or(-1))
}

/// `delurio check <folder> --format sarif --strict --no-app`: its stdout and exit code
fn check(folder: &str) -> (String, i32) {
    let out = Command::new(BIN)
        .args(["check", folder, "--format", "sarif", "--strict", "--no-app", "--no-switch"])
        .output()
        .unwrap();
    (String::from_utf8(out.stdout).unwrap(), out.status.code().unwrap_or(-1))
}

/// the edits an editor holds unsaved: (file, text found, text put in its place)
const EDITS: [(&str, &str, &str); 3] = [
    ("edit/catalog/en.json", "\"", "\"ğ日本語"),
    ("archive/flow.yaml", "states:\n", "states:\n  kayıp: { type: final }\n"),
    ("domain/note.yaml", "kind:", "# ı İ 日本語\nbilinmeyen: 1\nkind:"),
];

#[test]
fn a_child_given_the_buffers_finds_what_the_check_finds_once_they_are_saved() {
    let root = notes("same");
    let settings = Settings { app: None, strict: true, baseline: None };
    let mut buffers: Buffers = BTreeMap::new();
    let mut over = Overlay::on_disk();
    for (file, from, to) in EDITS {
        let path = format!("{root}/{file}");
        let text = std::fs::read_to_string(&path).unwrap().replacen(from, to, 1);
        buffers.insert(path.clone(), Some(Arc::from(text.as_str())));
        over.put(&path, text);
    }
    // a file only the editor has, and one it deleted
    let made = format!("{root}/edit/catalog/tr.json");
    buffers.insert(made.clone(), Some(Arc::from("{ \"ş\": \"ş\" }")));
    over.put(&made, "{ \"ş\": \"ş\" }");
    let gone = format!("{root}/restore/binding.yaml");
    buffers.insert(gone.clone(), None);
    over.delete(&gone);
    let sources: Arc<dyn Sources> = Arc::new(over);
    let plan = Plan::of(&root, &sources);
    let mut asked = Vec::new();
    for part in plan.units.iter().map(|u| Part::Unit(u.clone())).chain([Part::Shared]) {
        let reads = plan.reads(&part, &sources);
        let request = Request::part(&plan, &part, &reads, &buffers, &settings);
        // only the buffers its reads hold
        assert!(request.buffers.iter().all(|b| reads.holds(&b.path)), "{part:?}");
        asked.push((part, request));
    }
    let given: Vec<(String, String, i32)> = asked.iter().map(|(_, request)| child(request)).collect();

    // the same buffers, saved
    for (path, text) in &buffers {
        match text {
            Some(text) => std::fs::write(path, text.as_bytes()).unwrap(),
            None => std::fs::remove_file(path).unwrap(),
        }
    }
    let saved = Plan::of(&root, &(Arc::new(Disk) as Arc<dyn Sources>));
    assert_eq!(saved, plan);
    // the folder's check reads the saved files: what `delurio check` finds
    let request = Request::folder(&saved, &settings);
    assert!(request.buffers.is_empty());
    let (sarif, said, exit) = child(&request);
    assert!(said.is_empty(), "{said}");
    assert_eq!((sarif, exit), check(&root), "the folder");
    let mut found_any = false;
    for ((part, request), (sarif, said, exit)) in asked.iter().zip(given) {
        assert!(said.is_empty(), "{part:?}: {said}");
        match part {
            Part::Unit(unit) => assert_eq!((sarif.as_str(), exit), (check(unit).0.as_str(), check(unit).1), "{part:?}"),
            Part::Whole => unreachable!("the folder is checked on its saved files, above"),
            Part::Shared => {
                // the shared files' findings: on no unit's files
                let doc: serde_json::Value = serde_json::from_str(&sarif).unwrap();
                let results = doc["runs"][0]["results"].as_array().unwrap();
                // the key the domain file does not take
                assert!(!results.is_empty(), "the shared files' findings");
                for r in results {
                    let file = r["locations"][0]["physicalLocation"]["artifactLocation"]["uri"].as_str().unwrap();
                    assert_eq!(plan.part_of(file), Some(Part::Shared), "{file}");
                }
            }
        }
        found_any |= sarif.contains("\"ruleId\"");
        assert_eq!(request.version, 1);
    }
    assert!(found_any, "the edits give findings");
    let _ = std::fs::remove_dir_all(Path::new(&root).parent().unwrap());
}

#[test]
fn a_request_the_child_cannot_read_is_said_with_nothing_found() {
    for (input, said) in [
        ("{\"version\":2,\"run\":{}}", "of version 2; this one reads 1"),
        ("{\"version\":1}", "missing field `run`"),
        ("not json", "the request is not one"),
    ] {
        let mut c = Command::new(BIN)
            .arg("__check")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = c.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{input}");
        assert!(out.stdout.is_empty(), "{input}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(said),
            "{input}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
#[cfg(target_os = "linux")]
fn a_check_held_to_less_memory_than_it_needs_says_so() {
    let root = notes("large");
    // a buffer larger than the child may hold: it runs out reading its request
    let mut buffers: Buffers = BTreeMap::new();
    buffers.insert(format!("{root}/edit/catalog/en.json"), Some(Arc::from("ş".repeat(16 * 1024 * 1024).as_str())));
    let plan = Plan::of(&root, &(Arc::new(Disk) as Arc<dyn Sources>));
    let part = Part::Unit(format!("{root}/edit"));
    let reads = plan.reads(&part, &(Arc::new(Disk) as Arc<dyn Sources>));
    let request = Request::part(&plan, &part, &reads, &buffers, &Settings::default());
    let program = Program { path: BIN.into(), args: vec!["__check".to_string()] };
    let (tx, rx) = mpsc::channel();
    let limit = Limit { memory_mb: 24, setting: UNIT_MEMORY_SETTING, threads: None };
    spawn(&program, &request, &limit, move |outcome, took| tx.send((outcome, took)).unwrap()).unwrap();
    let (outcome, _) = rx.recv_timeout(Duration::from_secs(60)).unwrap();
    assert_eq!(outcome, Outcome::TooLarge { limit_mb: 24, setting: UNIT_MEMORY_SETTING });
    assert_eq!(
        outcome.message().as_deref(),
        Some("CHECK_TOO_LARGE: this check needs more memory than its 24 MB: raise the setting check.unitMemoryMb")
    );
    // the same check with room, and without the buffer: it runs
    let request = Request::part(&plan, &part, &reads, &BTreeMap::new(), &Settings::default());
    let (tx, rx) = mpsc::channel();
    let limit = Limit { memory_mb: 2048, ..limit };
    spawn(&program, &request, &limit, move |outcome, took| tx.send((outcome, took)).unwrap()).unwrap();
    assert!(matches!(rx.recv_timeout(Duration::from_secs(60)).unwrap().0, Outcome::Found { exit: 0..=2, .. }));
    let _ = std::fs::remove_dir_all(Path::new(&root).parent().unwrap());
}

/// by hand, a unit of a real folder through `spawn`, at the limit given: `DELURIO_T1_UNIT=<unit> DELURIO_T1_MB=<MB>
/// DELURIO_T1_EXPECT=found|too-large cargo test --release -p delurio --test check_child -- --ignored --nocapture`
/// (videos.produce of delurio's graphs, 21 Dec 2026, release: found at 2048 and at 1024, in 83 and 99 s at 764 MB
/// resident, and too large at 512, after 18 s; S1 §4 put its floor at 0.26.0 at 1,589 to 1,637 MB)
#[test]
#[ignore = "a unit DELURIO_T1_UNIT names, by hand"]
fn a_unit_at_a_limit_by_hand() {
    let unit = std::env::var("DELURIO_T1_UNIT").expect("DELURIO_T1_UNIT");
    let memory_mb: u64 = std::env::var("DELURIO_T1_MB").expect("DELURIO_T1_MB").parse().unwrap();
    let expect = std::env::var("DELURIO_T1_EXPECT").expect("DELURIO_T1_EXPECT");
    let root = Path::new(&unit).parent().unwrap().to_string_lossy().into_owned();
    let disk: Arc<dyn Sources> = Arc::new(Disk);
    let plan = Plan::of(&root, &disk);
    let part = Part::Unit(unit.clone());
    let reads = plan.reads(&part, &disk);
    let request =
        Request::part(&plan, &part, &reads, &BTreeMap::new(), &Settings { strict: true, ..Settings::default() });
    let program = Program { path: BIN.into(), args: vec!["__check".to_string()] };
    let (tx, rx) = mpsc::channel();
    let limit = Limit { memory_mb, setting: UNIT_MEMORY_SETTING, threads: None };
    spawn(&program, &request, &limit, move |outcome, took| tx.send((outcome, took)).unwrap()).unwrap();
    let (outcome, took) = rx.recv_timeout(Duration::from_secs(1800)).unwrap();
    let said = match &outcome {
        Outcome::Found { sarif, exit } => {
            format!("found, exit {exit}, {} findings", sarif.matches("\"ruleId\"").count())
        }
        other => other.message().unwrap_or_else(|| format!("{other:?}")),
    };
    eprintln!("{unit} at {memory_mb} MB: {said}, in {took:?}");
    match expect.as_str() {
        "found" => assert!(matches!(outcome, Outcome::Found { .. }), "{said}"),
        _ => assert_eq!(outcome, Outcome::TooLarge { limit_mb: memory_mb, setting: UNIT_MEMORY_SETTING }),
    }
}
