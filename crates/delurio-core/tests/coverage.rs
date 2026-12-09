// Paths that cover every state and every transition, and the coverage check (#4): the acceptance of the issue on a
// fixture with branches and a retry loop, why what cannot be taken cannot, and the command over coverage reports.

use std::collections::HashSet;

use delurio_core::coverage::{Reached, coverage_lines, coverage_main, judge, write_report};
use delurio_core::graph::load;
use delurio_core::model::{By, Cover, Model, cover, cover_capped, transitions_of};
use indexmap::IndexMap;

fn fixture(name: &str) -> String {
    format!("{}/tests/coverage/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn model(name: &str) -> Model {
    Model::new(load(&fixture(name)).unwrap().flow)
}

/// the longest of the retry fixture's shortest ways: EMAIL, SENT, then three wrong codes, each SUBMIT and its rule
const CAP: usize = 8;

/// a report of what the paths reached, as a replay that walked each of them would write it
fn report_of(paths: &[&delurio_core::model::CoverPath]) -> String {
    let mut r = Reached::default();
    for p in paths {
        r.states.extend(p.states.iter().cloned());
        r.transitions.extend(p.transitions.iter().cloned());
    }
    write_report(&IndexMap::from([("fixture.retry".to_string(), r)]))
}

fn file(name: &str, text: &str) -> String {
    let dir = format!("{}/coverage-{}", env!("CARGO_TARGET_TMPDIR"), std::process::id());
    std::fs::create_dir_all(&dir).unwrap();
    let path = format!("{dir}/{name}");
    std::fs::write(&path, text).unwrap();
    path
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

// "On a fixture with branches and a retry loop, every state and transition is covered and no path exceeds the cap"
#[test]
fn paths_together_cover_every_state_and_transition_within_the_cap() {
    let m = model("retry");
    let c = cover_capped(&m, By::All, None, None, Some(CAP)).unwrap();
    assert!(c.unreached.is_empty(), "everything is reached: {:?}", c.why);
    let states: HashSet<&String> = c.paths.iter().flat_map(|p| &p.states).collect();
    let transitions: HashSet<&String> = c.paths.iter().flat_map(|p| &p.transitions).collect();
    for s in m.flow().state_names() {
        assert!(states.contains(&s.to_string()), "state {s} is on no path");
    }
    let all = transitions_of(m.flow());
    assert_eq!(all.len(), 11, "the fixture's transitions");
    for t in &all {
        assert!(transitions.contains(t), "transition {t} is on no path");
    }
    for p in &c.paths {
        assert!(p.transitions.len() <= CAP, "{} takes {} steps", p.id, p.transitions.len());
    }
    // the loop is walked only as far as something new lies: the longest path is the one to the lockout
    assert_eq!(c.paths.iter().map(|p| p.transitions.len()).max(), Some(CAP));
    // what each path is kept for, states and transitions together, is the whole flow, each once
    let kept: Vec<&String> = c.paths.iter().flat_map(|p| &p.covers).collect();
    assert_eq!(kept.len(), m.flow().state_names().len() + all.len());
    // the same paths take every transition: `transitions` alone gives the same ones, and passes every state
    let by_transitions = cover(&m, By::Transitions, None, None).unwrap();
    assert_eq!(
        by_transitions.paths.iter().map(|p| &p.id).collect::<Vec<_>>(),
        c.paths.iter().map(|p| &p.id).collect::<Vec<_>>()
    );
}

#[test]
fn a_way_longer_than_the_cap_is_no_path_and_says_so() {
    let c = cover_capped(&model("retry"), By::All, None, None, Some(CAP - 1)).unwrap();
    assert_eq!(c.unreached, ["locked_out", "checking|always|3"]);
    assert_eq!(c.why["checking|always|3"], "its shortest way takes 8 steps, more than the cap of 7");
    assert_eq!(c.why["locked_out"], "its shortest way takes 8 steps, more than the cap of 7");
    assert!(c.paths.iter().all(|p| p.transitions.len() < CAP));
}

// "Two runs give byte-identical paths"
#[test]
fn two_runs_give_the_same_paths() {
    let m = model("retry");
    let first: Cover = cover_capped(&m, By::All, None, None, Some(CAP)).unwrap();
    let again = cover_capped(&model("retry"), By::All, None, None, Some(CAP)).unwrap();
    assert_eq!(format!("{first:?}"), format!("{again:?}"));
    assert_eq!(report_of(&first.paths.iter().collect::<Vec<_>>()), report_of(&again.paths.iter().collect::<Vec<_>>()));
}

// "Report transitions no path can cover in this model, with the reason"
#[test]
fn what_no_situation_takes_is_listed_with_why() {
    let c = cover(&model("untakeable"), By::All, None, None).unwrap();
    assert_eq!(c.unreached, ["never", "picking|GO|2", "picking|BOTH|0"]);
    assert_eq!(c.why["never"], "the transitions that lead to it (picking|GO|2, picking|BOTH|0) are never taken");
    assert_eq!(
        c.why["picking|GO|2"],
        "wherever its guard holds in picking, an alternative before it (picking|GO|0, picking|GO|1) holds too and is taken"
    );
    assert_eq!(
        c.why["picking|BOTH|0"],
        "its guard (plan == 'paid' and plan == 'free') holds in no situation that reaches picking"
    );
    let c = cover(&model("untakeable"), By::States, None, None).unwrap();
    assert_eq!(c.unreached, ["never"]);
    assert_eq!(c.why.len(), 1);
}

// "Deleting the path that covers one transition makes the coverage command fail and name the transition"
#[test]
fn the_coverage_command_fails_on_a_transition_no_walk_reached() {
    let dir = fixture("retry");
    let c = cover_capped(&model("retry"), By::All, None, None, Some(CAP)).unwrap();
    let whole = file("whole.json", &report_of(&c.paths.iter().collect::<Vec<_>>()));
    let judged = judge(&[&dir], &[&whole]).unwrap();
    assert_eq!(judged.len(), 1);
    assert!(judged[0].missing.is_empty(), "{:?}", judged[0].missing);
    assert_eq!(coverage_lines(&judged), ["fixture.retry: 6 of 6 states, 11 of 11 transitions reached"]);
    assert_eq!(coverage_main(&args(&[&dir, "--report", &whole])), 0);

    // a path kept for a transition no other path takes, left out of the walks
    let (k, only) = c
        .paths
        .iter()
        .enumerate()
        .find_map(|(k, p)| {
            p.covers
                .iter()
                .find(|t| {
                    t.contains('|') && c.paths.iter().enumerate().all(|(j, q)| j == k || !q.transitions.contains(t))
                })
                .map(|t| (k, t.clone()))
        })
        .expect("a transition one path alone takes");
    let rest: Vec<_> = c.paths.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, p)| p).collect();
    let short = file("short.json", &report_of(&rest));
    let judged = judge(&[&dir], &[&short]).unwrap();
    assert!(judged[0].missing.contains(&only), "{only} is named: {:?}", judged[0].missing);
    let lines = coverage_lines(&judged);
    assert!(lines.contains(&format!("  not reached: transition {only}")), "{lines:?}");
    assert_eq!(coverage_main(&args(&[&dir, "--report", &short])), 2);
    // two reports are read together: the one left out makes up for it
    let part = file("part.json", &report_of(&[&c.paths[k]]));
    assert_eq!(coverage_main(&args(&[&dir, "--report", &short, "--report", &part])), 0);
}

// "A missing or malformed report is an error, never a pass"
#[test]
fn a_missing_or_malformed_report_is_an_error() {
    let dir = fixture("retry");
    let missing = format!("{}/coverage-none/absent.json", env!("CARGO_TARGET_TMPDIR"));
    assert_eq!(coverage_main(&args(&[&dir, "--report", &missing])), 1);
    for (name, text) in [
        ("not-json.json", "{"),
        ("no-schema.json", r#"{ "flows": {} }"#),
        ("other-schema.json", r#"{ "schema": "delurio-graph/0", "flows": {} }"#),
        (
            "states-not-a-list.json",
            r#"{ "schema": "delurio-coverage/0", "flows": { "fixture.retry": { "states": "choosing", "transitions": [] } } }"#,
        ),
        (
            "no-transitions.json",
            r#"{ "schema": "delurio-coverage/0", "flows": { "fixture.retry": { "states": [] } } }"#,
        ),
        ("other-key.json", r#"{ "schema": "delurio-coverage/0", "flows": {}, "passed": true }"#),
    ] {
        let f = file(name, text);
        assert_eq!(coverage_main(&args(&[&dir, "--report", &f])), 1, "{name}");
        assert!(judge(&[&dir], &[&f]).is_err(), "{name}");
    }
    // a report that names no flow given is no error: the flows given are not reached
    let other = file(
        "other-flow.json",
        r#"{ "schema": "delurio-coverage/0", "flows": { "elsewhere": { "states": [], "transitions": [] } } }"#,
    );
    assert_eq!(coverage_main(&args(&[&dir, "--report", &other])), 2);
    let judged = judge(&[&dir], &[&other]).unwrap();
    assert_eq!(
        coverage_lines(&judged)[0],
        "fixture.retry: 0 of 6 states, 0 of 11 transitions reached (no report names it)"
    );
    // no report at all is a usage error
    assert_eq!(coverage_main(&args(&[&dir])), 1);
}
