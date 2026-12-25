// A check child's SARIF read back (`delurio_check::sarif`) is the check's own findings: on every example, with the
// application's code and without, marked by a baseline or not, and on a folder that cannot be loaded (its graph a
// folder's path), each finding's rule, level, words, file, place, graph,
// element and baseline state are what the check found (a note keeps its words, at its finding's place). Placed by
// delurio-lang, a finding read back has the range the finding itself has, on Turkish and Japanese text too (F(lsp.serve)
// `places-right-in-every-script`), and moves with the text typed after the check read it.

use delurio_check::sarif::read;
use delurio_core::check::{BaselineState, CheckResult, Report, check_folders, mark_baseline, sarif_text};
use delurio_core::nodepath::{cwd, normalize, resolve};
use delurio_lang::workspace::Change;
use delurio_lang::{Age, Diagnostic, Encoding, Position, Range, Tier, Workspace};

fn repository() -> String {
    normalize(&format!("{}/../..", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string()
}

fn examples() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(format!("{}/examples", repository()))
        .unwrap()
        .map(|e| e.unwrap().path().to_string_lossy().into_owned())
        .filter(|p| std::path::Path::new(p).is_dir())
        .collect();
    names.sort();
    names
}

fn temp(name: &str) -> String {
    let at = std::env::temp_dir().join(format!("delurio-sarif-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&at);
    std::fs::create_dir_all(&at).unwrap();
    at.to_string_lossy().into_owned()
}

/// what reading the SARIF back can give of a finding: its file absolute, a note's words at its own place, and only
/// the notes SARIF writes (an assertion's and an unhandled event's)
fn as_read(r: &CheckResult, here: &str) -> CheckResult {
    let mut r = r.clone();
    r.file = resolve(&[here, &r.file]);
    let keeps_notes = r.rule == "assertion-violated" || r.rule == "event-unhandled";
    let (file, line, column) = (r.file.clone(), r.line, r.column);
    r.notes = if keeps_notes {
        r.notes
            .into_iter()
            .map(|mut n| {
                (n.file, n.line, n.column) = (file.clone(), line, column);
                n
            })
            .collect()
    } else {
        Vec::new()
    };
    r
}

fn round_trip(report: &Report, strict: bool) {
    let here = cwd();
    let found = read(&sarif_text(report, strict), &here).unwrap();
    assert_eq!(found.exit, report.exit_code(strict));
    assert_eq!(found.said, report.said);
    assert_eq!(found.version, delurio_core::check::VERSION);
    let expected: Vec<CheckResult> = report.results.iter().map(|r| as_read(r, &here)).collect();
    assert_eq!(found.results.len(), expected.len());
    for (got, want) in found.results.iter().zip(&expected) {
        assert_eq!(got, want);
    }
}

#[test]
fn every_finding_of_the_examples_reads_back_as_the_check_found_it() {
    let mut seen = 0;
    for example in examples() {
        for app in [None, Some(repository())] {
            let mut report = check_folders(std::slice::from_ref(&example), app.as_deref());
            seen += report.results.len();
            round_trip(&report, false);
            round_trip(&report, true);
            // marked by a baseline: the report's own SARIF holds every finding's print, so each is unchanged
            let dir = temp("baseline");
            let file = format!("{dir}/delurio.baseline.sarif");
            std::fs::write(&file, sarif_text(&report, true)).unwrap();
            mark_baseline(&mut report, &file).unwrap();
            assert!(report.results.iter().all(|r| r.baseline_state == Some(BaselineState::Unchanged)));
            round_trip(&report, true);
        }
    }
    assert!(seen > 0, "the examples gave no finding to read back");
}

#[test]
fn a_citation_in_code_reads_back_at_its_file() {
    let root = temp("citations");
    std::fs::create_dir_all(format!("{root}/graphs/a")).unwrap();
    std::fs::create_dir_all(format!("{root}/src")).unwrap();
    let flow = "schema: delurio-graph/0\nkind: flow\nid: a.b\ntitle: A\ninitial: s\nstates:\n  s: { type: final }\n";
    std::fs::write(format!("{root}/graphs/a/flow.yaml"), flow).unwrap();
    std::fs::write(format!("{root}/delurio.yaml"), "delurio: 0.29.0\ncheck: { citations: [src] }\n").unwrap();
    std::fs::write(format!("{root}/src/a.ts"), "// F(b) `s`, F(b) `t`\n").unwrap();
    let report = check_folders(&[format!("{root}/graphs")], Some(&root));
    assert!(report.results.iter().any(|r| r.rule == "citation-unknown" && r.file.ends_with("src/a.ts")));
    round_trip(&report, true);
}

#[test]
fn a_finding_read_back_has_its_findings_range_in_every_script() {
    let root = temp("ranges");
    let unit = format!("{root}/düzenle-日本語");
    std::fs::create_dir_all(&unit).unwrap();
    // an event no state handles, after Turkish and Japanese words on its line: bytes and UTF-16 units differ there
    let flow = "schema: delurio-graph/0\nkind: flow\nid: ğ.ş\ntitle: İş akışı ğüşıöç 日本語\ninitial: başla\nstates:\n  \
                başla:\n    title: \"ılık 日本語\"\n    on: { GİT: { target: yok_日本 } }\n";
    let path = format!("{unit}/flow.yaml");
    std::fs::write(&path, flow).unwrap();
    let mut ws = Workspace::on_disk(&root);
    ws.open(&path, flow, 1);
    let snap = ws.snapshot();
    let report = snap.reading(|| check_folders(std::slice::from_ref(&root), None));
    // the target names no state: the flow cannot be loaded, and the load says so at the event's key, GİT
    let target = report.results.iter().find(|r| r.message.contains("yok_日本")).expect("the unknown target is found");
    assert_eq!((target.rule.as_str(), target.line, target.column), ("load", 9, 11));
    round_trip(&report, true);
    let found = read(&sarif_text(&report, false), &cwd()).unwrap();
    let back = found.results.iter().find(|r| r.message == target.message).unwrap();
    let age = Age::of(&snap);
    let mine = Diagnostic::in_snapshot(as_read(target, &cwd()), Tier::T1, age, &snap);
    let theirs = Diagnostic::in_snapshot(back.clone(), Tier::T1, age, &snap);
    assert_eq!(mine, theirs);
    assert_eq!(&flow[theirs.bytes.clone()], "GİT");
    // line 9 (0-based 8), `    on: { GİT: …`: İ is one UTF-16 unit and two bytes
    let utf16 = Range::new(Position::new(8, 10), Position::new(8, 13));
    assert_eq!(theirs.range_in(&snap, Encoding::Utf16), utf16);
    let utf8 = Range::new(Position::new(8, 10), Position::new(8, 14));
    assert_eq!(theirs.range_in(&snap, Encoding::Utf8), utf8);
    // a word typed before it on its line after the check read the text: the finding is stale and moves with its token
    let typed = Change { range: Some(Range::new(Position::new(8, 4), Position::new(8, 4))), text: "ş".to_string() };
    assert!(ws.change(&path, &[typed], 2, Encoding::Utf16));
    let now = ws.snapshot();
    assert!(theirs.stale(&now));
    let moved = Range::new(Position::new(8, 11), Position::new(8, 14));
    assert_eq!(theirs.range_in(&now, Encoding::Utf16), moved);
}
